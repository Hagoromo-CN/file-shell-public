/*
  tools/diag-electron.js —— Electron 窗口黑屏诊断脚本

  为什么需要它？
    "窗口一片纯黑"可能是两类完全不同的故障：
      A. 渲染管线坏了（GPU/合成问题）—— 连 data: URL 都画不出来
      B. 渲染进程连不上本机服务（网络被阻断/代理劫持）—— data: 能画，http: 挂住
    两者的修法南辕北辙，靠猜会白折腾。这个脚本用三步测试把它们区分开。

  用法：
      先启动后端：python server\main.py
      再运行：    npx electron tools\diag-electron.js 8765
*/

'use strict';

const { app, BrowserWindow } = require('electron');
const http = require('http');
const path = require('path');

/**
 * 把 Electron 的用户数据目录重定向到项目内。
 *
 * ⚠️ 这一行很重要，不能漏。Electron 默认会把缓存、GPU 缓存、
 * Local Storage 等写到 %APPDATA%\Electron（在 C 盘），
 * 实测一次诊断就产生 52 个条目、约 1.6MB 垃圾。
 * 任何会启动 Electron 的脚本都必须自己做这个重定向，
 * 主程序 desktop/main.js 里已有同样的处理。
 *
 * 必须在 app ready 之前调用才生效。
 */
app.setPath('userData', path.join(__dirname, '..', '.electron-data'));

const PORT = process.argv[2] || process.env.FS_PORT || '';

/**
 * 是否关闭 Chromium 自身的沙箱。
 *
 * 为什么要有这个开关？Electron 的渲染进程运行在 Chromium 沙箱里，
 * 而该沙箱初始化需要一定的系统权限。在受限环境（安全软件接管、
 * 容器、某些企业策略）下，沙箱可能初始化失败，导致渲染进程
 * 永远起不来 —— 表现就是"窗口出现了但一片纯黑，且没有任何加载回调"。
 *
 * 设 DIAG_NO_SANDBOX=1 即可验证是不是这个原因。
 */
if (process.env.DIAG_NO_SANDBOX === '1') {
  app.commandLine.appendSwitch('no-sandbox');
}

// 同样地，GPU 进程起不来也会连累渲染。这里可选关闭硬件加速做对比。
if (process.env.DIAG_NO_GPU === '1') {
  app.disableHardwareAcceleration();
}

function log(msg) {
  // 同时写 stdout 和 stderr，确保无论宿主怎么捕获都能看到
  const line = '[diag] ' + msg;
  console.log(line);
  console.error(line);
}

/** 用 Node 原生 http 请求一次后端，测"主进程"这一侧的网络。 */
function probeFromMainProcess(port) {
  return new Promise((resolve) => {
    const started = Date.now();
    const req = http.get(
      { host: '127.0.0.1', port: Number(port), path: '/api/info', timeout: 8000 },
      (res) => {
        let bytes = 0;
        res.on('data', (chunk) => { bytes += chunk.length; });
        res.on('end', () => {
          log(`第1步 主进程 HTTP 请求 -> ${res.statusCode}，${bytes} 字节，耗时 ${Date.now() - started}ms`);
          resolve(true);
        });
      }
    );
    req.on('error', (err) => {
      log(`第1步 主进程 HTTP 请求失败 -> ${err.message}`);
      resolve(false);
    });
    req.on('timeout', () => {
      log('第1步 主进程 HTTP 请求超时（8秒）');
      req.destroy();
      resolve(false);
    });
  });
}

/** 给 Promise 套一个超时。

 * 为什么必须有？loadURL 在渲染管线卡死时会【永远不返回】，
 * 不加超时的话整个诊断脚本会一直挂着（实测挂了 10 分钟没退出），
 * 既看不到结论也占着进程。超时后强制往下走，才能拿到"卡在哪一步"。 */
function withTimeout(promise, ms, label) {
  return new Promise((resolve) => {
    let done = false;
    const timer = setTimeout(() => {
      if (done) return;
      done = true;
      log(`${label} 超过 ${ms}ms 仍未返回（挂起）`);
      resolve({ timedOut: true });
    }, ms);

    promise.then(
      (value) => {
        if (done) return;
        done = true;
        clearTimeout(timer);
        resolve({ timedOut: false, value });
      },
      (err) => {
        if (done) return;
        done = true;
        clearTimeout(timer);
        resolve({ timedOut: false, error: err });
      }
    );
  });
}

app.whenReady().then(async () => {
  log(`Electron ${process.versions.electron} / Chromium ${process.versions.chrome}`);
  log(`平台 ${process.platform} ${process.arch}，目标端口 ${PORT || '（未提供）'}`);

  // ---- 第 1 步：主进程能不能访问后端 ----
  if (PORT) {
    await probeFromMainProcess(PORT);
  } else {
    log('第1步 跳过（没给端口）');
  }

  const win = new BrowserWindow({
    width: 640,
    height: 420,
    show: false,
    backgroundColor: '#0f1115',
    webPreferences: { offscreen: false },
  });

  // ---- 第 2 步：data: URL 渲染测试 ----
  // 这个 URL 不经过任何网络，纯内存里的 HTML。
  // 能画出来 => 渲染管线正常；画不出来 => GPU/合成层有问题。
  let readyFired = false;
  const renderStart = Date.now();
  win.once('ready-to-show', () => {
    readyFired = true;
    log(`第2步 data: URL 触发 ready-to-show，耗时 ${Date.now() - renderStart}ms`);
  });

  const dataLoad = withTimeout(
    win.loadURL(
      'data:text/html;charset=utf-8,' +
      encodeURIComponent(
        '<body style="background:#0f1115;color:#fff;font:24px sans-serif;padding:30px">' +
        '<h1>RENDER_OK</h1><p>如果你能看到这行字，说明窗口渲染管线正常。</p></body>'
      )
    ),
    12000,
    '第2步 data: URL'
  );
  const dataResult = await dataLoad;

  if (dataResult.timedOut) {
    log('第2步 结论：渲染管线【卡死】，连纯内存 data URL 都画不出来');
  } else if (dataResult.error) {
    log(`第2步 data: URL 加载失败 -> ${dataResult.error.message}`);
  } else {
    log(`第2步 data: URL 加载完成，ready-to-show=${readyFired}，耗时 ${Date.now() - renderStart}ms`);
  }

  if (readyFired) {
    log('第2步 判定：渲染管线【正常】，黑屏原因不在 GPU');
  } else if (!dataResult.timedOut && !dataResult.error) {
    log('第2步 判定：内容已加载但未触发 ready-to-show -> 窗口无法完成首次绘制');
  }

  // ---- 第 3 步：http: URL 渲染测试 ----
  if (PORT) {
    const httpStart = Date.now();
    const httpResult = await withTimeout(
      win.loadURL(`http://127.0.0.1:${PORT}/`),
      12000,
      '第3步 http: URL'
    );

    if (httpResult.timedOut) {
      log('第3步 结论：http 加载挂起 -> 渲染进程网络被阻断，或第2步已卡死导致后续无从谈起');
    } else if (httpResult.error) {
      log(`第3步 http: URL 加载失败 -> ${httpResult.error.message}（耗时 ${Date.now() - httpStart}ms）`);
    } else {
      log(`第3步 http: URL 加载成功，耗时 ${Date.now() - httpStart}ms`);
      log('第3步 结论：渲染进程能访问本机服务，链路通畅');
    }
  } else {
    log('第3步 跳过（没给端口）');
  }

  win.show();
  setTimeout(() => {
    log('诊断结束，退出');
    app.exit(0);
  }, 1500);
});
