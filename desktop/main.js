/*
  desktop/main.js — Electron 主进程

  它的角色：一个"外壳"。
    真正的传输逻辑全在 Python 后端里，Electron 只负责三件事：
      1. 启动时把 Python 服务拉起来
      2. 开一个窗口，加载 http://127.0.0.1:端口
      3. 退出时把 Python 进程干净地关掉

  为什么用 Python 做引擎、Electron 做壳？
    因为你选了 Python 技术栈，文件传输、路径处理这些用 Python 写最顺手；
    而 Electron 能给一个像样的桌面窗口和托盘图标，用户不用开命令行。
    代价是要同时装 Python 和 Node —— 这是这套组合的固有成本。
*/

'use strict';

const { app, BrowserWindow, Menu, shell, dialog } = require('electron');
const { spawn } = require('child_process');
const fs = require('fs');
const path = require('path');
const net = require('net');

// ---------------------------------------------------------------- 启动前的关键开关
// ⚠️ 这一段的每一项都必须在 app ready 之前设置，放到后面就完全不生效了。

/**
 * 关闭 GPU 硬件加速。
 *
 * 为什么要关？Windows 上 Electron"窗口一片纯黑、什么都不显示"最常见的原因
 * 就是显卡驱动与 Chromium 的硬件合成不兼容 —— 窗口创建成功了，但画面没能
 * 合成出来，于是只剩 backgroundColor 那个纯色底。
 *
 * 代价：失去 GPU 加速，页面滚动/动画略微费 CPU。但本项目界面极简、
 * 没有动画，这点开销完全可以忽略，换来的是"在谁的电脑上都能正常显示"。
 *
 * 如果你确定自己机器没问题、想要 GPU 加速，设环境变量 FILE_SHELL_GPU=1 即可恢复。
 */
if (process.env.FILE_SHELL_GPU !== '1') {
  app.disableHardwareAcceleration();
}

/**
 * 强制不走任何代理。
 *
 * 为什么要管这个？Electron 默认继承系统代理设置。如果系统里配了代理
 * （比如 Clash 的 127.0.0.1:7890）而代理软件没在运行，那么窗口加载
 * http://127.0.0.1:端口 这个本地地址时也会被扔给那个死掉的代理，
 * 结果就是页面永远加载不出来 —— 又是一个黑屏。
 *
 * 本应用只和本机的 Python 服务通信，完全不需要上网，
 * 所以直接写死"不使用代理"是最安全的选择。
 */
app.commandLine.appendSwitch('proxy-server', 'direct://');
app.commandLine.appendSwitch('no-proxy-server');

// ⚠️ 这里曾经加过 disable-gpu-compositing 和 disable-software-rasterizer，
// 结果导致窗口彻底画不出任何东西（一片纯黑）。原因：
//   disableHardwareAcceleration() 关掉 GPU 后，Chromium 会自动退回"软件渲染"；
//   而 disable-software-rasterizer 又把软件渲染器也禁用了 ——
//   等于把 GPU 和 CPU 两条绘制路径同时切断，页面自然什么都渲染不出来。
// 教训：关闭硬件加速后，绝对不要再禁用软件光栅化，那是最后的兜底绘制手段。

/**
 * 把 Electron 自己的用户数据目录也挪出 C 盘。
 *
 * Electron 默认把窗口状态、缓存、Cookie 等写到 %APPDATA%\Electron（在 C 盘）。
 * 这里改到项目目录下的 .electron-data，做到"整个应用的所有文件都在 H 盘项目里"，
 * 卸载时删掉项目文件夹就干干净净，C 盘不留任何残留。
 */
app.setPath('userData', path.join(
  app.isPackaged ? process.resourcesPath : path.join(__dirname, '..'),
  '.electron-data'
));

// ---------------------------------------------------------------- 日志
// 为什么要写文件？因为窗口黑屏时你看不到任何报错，命令行窗口也常被忽略。
// 落到磁盘上的日志能在事后告诉我们"到底卡在哪一步"。
// 注意：日志写在项目目录（H 盘），不写 C 盘。

const LOG_FILE = () => path.join(app.isPackaged ? process.resourcesPath : path.join(__dirname, '..'), 'desktop.log');

function log(message) {
  const line = `[${new Date().toISOString()}] ${message}`;
  console.log(line);
  try {
    fs.appendFileSync(LOG_FILE(), line + '\n', 'utf8');
  } catch {
    // 日志写不进去不能影响主流程，吞掉异常即可
  }
}

// ---------------------------------------------------------------- 路径处理

/**
 * 项目根目录。
 * 开发时是 H:\File_Shell；打包后是 resources 目录。
 */
function projectRoot() {
  return app.isPackaged ? process.resourcesPath : path.join(__dirname, '..');
}

/**
 * 收到的文件存哪里。
 *
 * 之前用的是 app.getPath('documents')，也就是 C:\Users\你\Documents\FileShell。
 * 现在改成项目目录下的 downloads，理由：
 *   1. 所有文件都集中在项目里，好找、好清理，不会散落到 C 盘
 *   2. 命令行版和桌面版共用同一个目录，两边看到的文件列表一致
 *      （以前两个版本各存各的，很容易让人以为"文件传丢了"）
 *   3. 拷走项目文件夹就等于带走了全部数据
 *
 * 如需临时改到别处，设环境变量 FILE_SHELL_DIR 即可，无需改代码。
 */
const DOWNLOAD_DIR = () =>
  process.env.FILE_SHELL_DIR || path.join(projectRoot(), 'downloads');

/**
 * 找出后端可执行文件。
 *
 * 后端已从 Python 重写为 Rust（server/ 目录，产物是单个可执行文件），
 * 桌面壳只需要把它拉起来，不再需要探测 Python 命令、注入 PYTHONPATH。
 * 开发时二进制在 server/target/release/；打包后随 extraResources 走。
 */
function serverBinary() {
  const packaged = path.join(process.resourcesPath, 'server', 'target', 'release', 'file-shell.exe');
  if (app.isPackaged && fs.existsSync(packaged)) return packaged;
  const dev = path.join(__dirname, '..', 'server', 'target', 'release', 'file-shell.exe');
  if (fs.existsSync(dev)) return dev;
  // 开发机上可能只有 debug 构建
  const debug = path.join(__dirname, '..', 'server', 'target', 'debug', 'file-shell.exe');
  if (fs.existsSync(debug)) return debug;
  return null;
}

// ---------------------------------------------------------------- 后端进程管理

let serverProcess = null;
let serverPort = null;

/** 找一个空闲端口。让操作系统分配（端口 0）最可靠，不会撞车。 */
function findFreePort() {
  return new Promise((resolve, reject) => {
    const probe = net.createServer();
    probe.once('error', reject);
    probe.once('listening', () => {
      const { port } = probe.address();
      probe.close(() => resolve(port));
    });
    probe.listen(0, '127.0.0.1');
  });
}

async function startServer() {
  const binary = serverBinary();
  if (!binary) {
    throw new Error(
      '没有找到后端程序 file-shell.exe。请先在项目里执行：\n' +
      '  cd server && cargo build --release'
    );
  }

  serverPort = await findFreePort();
  const dir = DOWNLOAD_DIR();

  // 通过环境变量把配置传给后端（Rust 版读 FILE_SHELL_PORT / FILE_SHELL_DIR）
  const env = Object.assign({}, process.env, {
    FILE_SHELL_PORT: String(serverPort),
    FILE_SHELL_DIR: dir,
  });

  serverProcess = spawn(binary, [], {
    cwd: path.join(__dirname, '..'),
    env,
    windowsHide: true,               // 不在桌面弹出一个黑色控制台窗口
  });

  // 把后端的输出转到 Electron 的控制台，方便排查问题
  serverProcess.stdout.on('data', (chunk) => process.stdout.write(`[server] ${chunk}`));
  serverProcess.stderr.on('data', (chunk) => process.stderr.write(`[server] ${chunk}`));

  serverProcess.on('error', (err) => {
    console.error('后端进程启动失败:', err.message);
  });

  // 后端自己崩了的话，把窗口里的内容换成错误提示，别让用户对着空白页发懵
  serverProcess.on('exit', (code, signal) => {
    if (code !== 0 && code !== null) {
      console.error(`后端进程异常退出，code=${code} signal=${signal}`);
    }
    serverProcess = null;
  });

  await waitForServer(serverPort);
  return serverPort;
}

/**
 * 轮询等待服务真正能连上。
 * spawn 返回只代表"进程启动了"，不代表"端口已经在监听了"，
 * 这中间通常有几百毫秒到几秒（Python 要加载依赖）。
 * 不等就绪就去加载页面，用户会看到"无法访问此网站"。
 */
function waitForServer(port, timeoutMs = 30000) {
  const deadline = Date.now() + timeoutMs;

  return new Promise((resolve, reject) => {
    const attempt = () => {
      const socket = net.createConnection({ host: '127.0.0.1', port });

      socket.once('connect', () => {
        socket.destroy();
        resolve();
      });

      socket.once('error', () => {
        socket.destroy();
        if (Date.now() > deadline) {
          reject(new Error('后端服务在 30 秒内没有启动成功，请查看控制台日志。'));
        } else {
          setTimeout(attempt, 250);
        }
      });

      socket.setTimeout(1500, () => socket.destroy());
    };

    attempt();
  });
}

/** 关窗口前先关 Python，否则会留下一个孤儿进程一直占着端口。 */
function stopServer() {
  if (!serverProcess) return;

  const child = serverProcess;
  serverProcess = null;

  // Windows 上 taskkill /T 才能连带杀掉子进程树；其它平台直接 SIGTERM
  if (process.platform === 'win32') {
    spawn('taskkill', ['/pid', String(child.pid), '/T', '/F'], { windowsHide: true });
  } else {
    child.kill('SIGTERM');
    // 给 2 秒优雅退出的时间，还没走就强杀
    setTimeout(() => { if (child.exitCode === null) child.kill('SIGKILL'); }, 2000);
  }
}

// ---------------------------------------------------------------- 窗口

let mainWindow = null;

function createWindow(port) {
  mainWindow = new BrowserWindow({
    width: 900,
    height: 860,
    minWidth: 380,
    minHeight: 560,
    title: 'File Shell',
    backgroundColor: '#0f1115',
    autoHideMenuBar: true,          // 默认藏起菜单栏，界面更干净

    // ⭐ 关键：先不显示窗口，等内容真正画好了再显示。
    //
    // 为什么要这样？Electron 默认是"窗口立刻出现，内容随后加载"。
    // 在加载完成前的那段时间里，你看到的就是 backgroundColor 那个纯色块
    // —— 也就是用户反馈的"一片纯黑"。如果加载因为任何原因卡住，
    // 这块纯黑就会永远停在那里。
    //
    // 改成 show:false + 监听 ready-to-show 后，窗口只会在页面确实渲染
    // 出来的那一刻才弹出，用户看到的永远是完整界面。
    show: false,

    webPreferences: {
      preload: path.join(__dirname, 'preload.js'),
      contextIsolation: true,       // 安全：渲染进程和 Node 环境隔离
      nodeIntegration: false,       // 安全：网页里不能直接 require
      sandbox: false,               // 需要 preload 用到 Node，所以关掉沙箱
    },
  });

  // 按 Alt 显示菜单栏
  mainWindow.setMenuBarVisibility(false);

  const target = `http://127.0.0.1:${port}`;
  log(`准备加载页面: ${target}`);

  // 内容画好后显示窗口
  mainWindow.once('ready-to-show', () => {
    log('页面已渲染完成，显示窗口');
    if (mainWindow) mainWindow.show();
  });

  // 兜底：万一 ready-to-show 因为某些驱动问题一直不触发，
  // 6 秒后也要把窗口显示出来，否则用户会以为程序没启动。
  // 此时至少能看到界面（哪怕是加载失败页），比什么都不出现要好。
  const fallback = setTimeout(() => {
    if (mainWindow && !mainWindow.isVisible()) {
      log('警告：6 秒内未收到 ready-to-show，强制显示窗口');
      mainWindow.show();
    }
  }, 6000);

  mainWindow.loadURL(target);

  // 页面加载失败时给个看得懂的提示，而不是纯黑或 Chromium 的恐龙页
  mainWindow.webContents.on('did-fail-load', (_e, code, desc, validatedURL) => {
    log(`页面加载失败: code=${code} desc=${desc} url=${validatedURL}`);
    clearTimeout(fallback);
    if (!mainWindow) return;
    mainWindow.loadURL(`data:text/html;charset=utf-8,${encodeURIComponent(`
      <body style="font-family:sans-serif;padding:40px;line-height:1.9;background:#0f1115;color:#e8eaf0">
        <h2 style="color:#f0616d">页面没能加载出来</h2>
        <p>错误代码：${code}<br>
           错误说明：${desc}<br>
           目标地址：${validatedURL}</p>
        <p>常见原因：</p>
        <ul>
          <li>系统代理软件（如 Clash）没在运行，但代理设置还开着 → 关掉系统代理后重启本程序</li>
          <li>Python 后端启动失败 → 打开项目里的 <code>desktop.log</code> 查看具体报错</li>
          <li>依赖没装好 → 执行 <code>pip install --target .pylibs -r requirements.txt</code></li>
        </ul>
      </body>`)}`);
    mainWindow.show();
  });

  // 加载成功后记录一条，方便事后确认"页面确实拿到了"
  mainWindow.webContents.on('did-finish-load', () => {
    log('页面加载完成');
    clearTimeout(fallback);
  });

  // 渲染进程崩溃（白屏/黑屏的另一大主因）时记录下来并提示
  mainWindow.webContents.on('render-process-gone', (_e, details) => {
    log(`渲染进程异常退出: ${details.reason} (code=${details.exitCode})`);
  });

  // 所有外部链接交给系统默认浏览器，不要在应用窗口里打开
  mainWindow.webContents.setWindowOpenHandler(({ url }) => {
    shell.openExternal(url);
    return { action: 'deny' };
  });

  // 调试快捷键：Ctrl+Shift+I 打开开发者工具。
  // 以后再遇到"窗口不对劲"，你可以自己看 Console 里的报错。
  mainWindow.webContents.on('before-input-event', (_event, input) => {
    if (input.control && input.shift && input.key.toLowerCase() === 'i') {
      mainWindow.webContents.toggleDevTools();
    }
  });

  mainWindow.on('closed', () => {
    clearTimeout(fallback);
    mainWindow = null;
  });
}

// ---------------------------------------------------------------- IPC：窗口和页面的通信桥

const { ipcMain } = require('electron');

ipcMain.handle('shell:get-state', () => ({
  port: serverPort,
  downloadDir: DOWNLOAD_DIR(),
  platform: process.platform,
  version: app.getVersion(),
}));

ipcMain.handle('shell:open-download-dir', async () => {
  const dir = DOWNLOAD_DIR();
  // 目录可能还没被创建，先建出来，否则打开会失败
  require('fs').mkdirSync(dir, { recursive: true });
  const result = await shell.openPath(dir);
  return { ok: !result, message: result };
});

ipcMain.handle('shell:restart-server', async () => {
  stopServer();
  const port = await startServer();
  if (mainWindow) mainWindow.loadURL(`http://127.0.0.1:${port}`);
  return { ok: true, port };
});

// ---------------------------------------------------------------- 应用生命周期

app.whenReady().then(async () => {
  try {
    const port = await startServer();
    createWindow(port);
  } catch (err) {
    dialog.showErrorBox('启动失败', err.message || String(err));
    app.quit();
    return;
  }

  // macOS 习惯：点 Dock 图标时如果没窗口就重新开一个
  app.on('activate', () => {
    if (BrowserWindow.getAllWindows().length === 0 && serverPort) {
      createWindow(serverPort);
    }
  });
});

app.on('window-all-closed', () => {
  stopServer();
  // Windows / Linux 上关掉所有窗口就退出；macOS 保持后台驻留
  if (process.platform !== 'darwin') app.quit();
});

app.on('before-quit', stopServer);

// 兜底：进程被强杀时也要尽量清理
process.on('exit', stopServer);
process.on('SIGINT', () => { stopServer(); process.exit(0); });
process.on('SIGTERM', () => { stopServer(); process.exit(0); });
