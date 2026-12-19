/*
  app.js — 前端全部交互逻辑

  一个重要选择：上传用 XMLHttpRequest 而不是更现代的 fetch。
  原因是 fetch 目前在浏览器里【拿不到上传进度】——它不支持监听请求体的发送进度。
  而 XHR 有 upload.onprogress 事件，能实时告诉用户传到百分之几了。
  这是"新技术不一定处处更好"的典型案例。
*/

'use strict';

// ---------------------------------------------------------------- 状态

/** 待发送的文件数组。用数组而不是直接读 input.files，
 *  因为 input.files 是只读的 FileList，没法删除其中某一项。 */
let pending = [];

// 缓存 DOM 元素，避免每次都去查（querySelector 是有开销的）
const $ = (id) => document.getElementById(id);

const dom = {
  hostLabel:   $('hostLabel'),
  addressList: $('addressList'),
  dirLabel:    $('dirLabel'),
  hotspotInfo: $('hotspotInfo'),
  hotspotSsid: $('hotspotSsid'),
  hotspotPwd:  $('hotspotPwd'),
  dropzone:    $('dropzone'),
  fileInput:   $('fileInput'),
  dropHint:    $('dropHint'),
  queue:       $('queue'),
  sendBtn:     $('sendBtn'),
  clearBtn:    $('clearBtn'),
  refreshBtn:  $('refreshBtn'),
  progressWrap:$('progressWrap'),
  progressFill:$('progressFill'),
  progressText:$('progressText'),
  speedText:   $('speedText'),
  statusText:  $('statusText'),
  fileList:    $('fileList'),
  fileCount:   $('fileCount'),
  pendingBox:  $('pendingBox'),
  pendingCount:$('pendingCount'),
  pendingNames:$('pendingNames'),
  pendingAccept:$('pendingAccept'),
  pendingReject:$('pendingReject'),
  doneToast:   $('doneToast'),
  qrBlock:     $('qrBlock'),
  qrCanvas:    $('qrCanvas'),
  qrToggle:    $('qrToggle'),
  qrClose:     $('qrClose'),
  folderInput: $('folderInput'),
  folderBtn:   $('folderBtn'),
  clipInput:   $('clipInput'),
  clipSend:    $('clipSend'),
  clipIncomingBox: $('clipIncomingBox'),
  clipIncoming:$('clipIncoming'),
  clipCopy:    $('clipCopy'),
  pinOverlay:  $('pinOverlay'),
  pinInput:    $('pinInput'),
  pinError:    $('pinError'),
  pinSubmit:   $('pinSubmit'),
  pinBack:     $('pinBack'),
  pinDisplay:  $('pinDisplay'),
  pinChangeBtn:$('pinChangeBtn'),
  dirChangeBtn:$('dirChangeBtn'),
  dirEditor:   $('dirEditor'),
  dirInput:    $('dirInput'),
  dirQuick:    $('dirQuick'),
  dirSave:     $('dirSave'),
  dirCancel:   $('dirCancel'),
  pinEditor:   $('pinEditor'),
  pinCurrent:  $('pinCurrent'),
  pinNew:      $('pinNew'),
  pinSave:     $('pinSave'),
  pinCancel:   $('pinCancel'),
  consoleToggle:$('consoleToggle'),
  consolePanel: $('consolePanel'),
  consoleBody:  $('consoleBody'),
  consoleClear:$('consoleClear'),
  consoleClose:$('consoleClose'),
  roleOverlay: $('roleOverlay'),
  roleServer:  $('roleServer'),
  roleReceiver:$('roleReceiver'),
  switchRoleBtn: $('switchRoleBtn'),
};

// ---------------------------------------------------------------- 小工具

/** 字节数转人类可读。和后端 human_size 保持一致的口径。 */
function humanSize(bytes) {
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let size = Number(bytes) || 0;
  let i = 0;
  while (size >= 1024 && i < units.length - 1) {
    size /= 1024;
    i++;
  }
  return i === 0 ? `${size} ${units[i]}` : `${size.toFixed(1)} ${units[i]}`;
}

/** 转速率，例如 "3.2 MB/s" */
function humanSpeed(bytesPerSec) {
  return `${humanSize(bytesPerSec)}/s`;
}

/** 根据扩展名挑一个图标，让列表更好扫读。 */
function iconOf(name) {
  const ext = (name.split('.').pop() || '').toLowerCase();
  if (['jpg', 'jpeg', 'png', 'gif', 'webp', 'bmp', 'heic', 'svg'].includes(ext)) return '🖼️';
  if (['mp4', 'mov', 'avi', 'mkv', 'webm', 'flv'].includes(ext)) return '🎬';
  if (['mp3', 'wav', 'flac', 'aac', 'm4a', 'ogg'].includes(ext)) return '🎵';
  if (['zip', 'rar', '7z', 'tar', 'gz', 'bz2'].includes(ext)) return '🗜️';
  if (['pdf'].includes(ext)) return '📕';
  if (['doc', 'docx', 'txt', 'md', 'rtf', 'pages'].includes(ext)) return '📄';
  if (['xls', 'xlsx', 'csv', 'numbers'].includes(ext)) return '📊';
  if (['ppt', 'pptx', 'key'].includes(ext)) return '📽️';
  if (['apk'].includes(ext)) return '🤖';
  if (['exe', 'msi', 'dmg', 'pkg', 'appimage', 'deb'].includes(ext)) return '⚙️';
  return '📦';
}

/** 时间戳转"刚刚 / 5分钟前 / 10-31 14:20"这种相对时间。 */
function timeAgo(ts) {
  const diff = Date.now() / 1000 - ts;
  if (diff < 60) return '刚刚';
  if (diff < 3600) return `${Math.floor(diff / 60)} 分钟前`;
  if (diff < 86400) return `${Math.floor(diff / 3600)} 小时前`;
  const d = new Date(ts * 1000);
  const pad = (n) => String(n).padStart(2, '0');
  return `${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

function setStatus(text, kind = '') {
  dom.statusText.textContent = text;
  dom.statusText.className = `status ${kind}`.trim();
}

// ---------------------------------------------------------------- PIN

/**
 * 带 PIN 的 fetch 封装：所有数据接口都要 x-pin 请求头。
 * PIN 存在 sessionStorage（标签页级，刷新还在，关掉就没了——
 * 比 localStorage 安全一点：别人拿到你电脑也读不到已打开的标签页）。
 */
function currentPin() {
  try { return sessionStorage.getItem('fs_pin') || ''; } catch { return ''; }
}

async function fsFetch(url, options) {
  const pin = currentPin();
  const headers = new Headers(options?.headers);
  if (pin) headers.set('x-pin', pin);
  return fetch(url, { ...options, headers });
}

/**
 * 启动 PIN 流程：
 *   1. 拉 /api/pin（开放接口）把 PIN 显示在地址卡 —— 服务器主人要把它
 *      告诉对端。注意：/api/pin 是开放的，同网段的人能直接读到 PIN，
 *      所以 PIN 防的是"随手乱连"，不是"主动枚举 API 的攻击者"——
 *      真正的数据接口全部 PIN 门禁，读到 PIN 之前什么都做不了。
 *   2. sessionStorage 里有 PIN 就静默验证（调一次 /api/files），
 *      通过就直接进；403 就清掉重新弹层。
 *   3. 没有就弹输入层。
 */
async function initPin() {
  // 第一步：显示角色选择弹层
  dom.roleOverlay.hidden = false;
  // 预取 PIN 显示用（服务器端角色需要显示给对端）
  try {
    const res = await fetch('/api/pin');
    if (res.ok) {
      const pin = (await res.json()).pin || '';
      dom.pinDisplay.textContent = pin || '（服务端未提供）';
      window.__currentPin = pin;   // PIN 编辑器预填
    }
  } catch { /* 忽略 */ }
}

/** 用户选了服务器端：跳过 PIN，直接进主界面 */
function selectServerRole() {
  dom.roleOverlay.hidden = true;
  // 服务器端角色：PIN 已知（从 /api/pin 预取），存入 sessionStorage
  // 这样 fsFetch 发请求时带 x-pin 头，/api/pin/set 等门禁接口才能通过
  if (window.__currentPin) {
    sessionStorage.setItem('fs_pin', window.__currentPin);
  }
  startApp();
}

/** 用户选了接收端：显示 PIN 输入弹层 */
function selectReceiverRole() {
  dom.roleOverlay.hidden = true;
  // 检查是否有已存的 PIN（静默验证）
  const stored = currentPin();
  if (stored) {
    // 静默验证
    fsFetch('/api/files').then((res) => {
      if (res.ok) {
        startApp();   // PIN 有效，直接进
      } else {
        showPinOverlay();  // PIN 失效，重新输入
      }
    }).catch(() => showPinOverlay());
  } else {
    showPinOverlay();
  }
  // Android：用 intent URL 跳转 Wi-Fi 热点设置页（WebView 内跳转，不需要 JNI）
  if (isAndroid()) {
    window.location.href = 'intent://#Intent;action=android.settings.WIFI_SETTINGS;end';
  }
}

/** 是否运行在 Android Tauri 壳里 */
function isAndroid() {
  try {
    return /Android/i.test(navigator.userAgent || '')
      && typeof window.__TAURI_INTERNALS__ !== 'undefined';
  } catch { return false; }
}

/** Tauri invoke 封装（非 Tauri 环境返回 null） */
async function invoke(cmd, args) {
  try {
    if (typeof window.__TAURI_INTERNALS__ !== 'undefined') {
      return await window.__TAURI_INTERNALS__.invoke(cmd, args || {});
    }
  } catch { /* 忽略 */ }
  return null;
}

function showPinOverlay() {
  dom.pinOverlay.hidden = false;
  dom.pinInput.value = '';
  dom.pinError.hidden = true;
  dom.pinInput.focus();
}

async function submitPin() {
  const pin = dom.pinInput.value.trim();
  if (!/^\d{6}$/.test(pin)) {
    dom.pinError.textContent = 'PIN 是 6 位数字';
    dom.pinError.hidden = false;
    return;
  }
  try {
    sessionStorage.setItem('fs_pin', pin);
    const res = await fsFetch('/api/files');
    if (res.ok) {
      dom.pinOverlay.hidden = true;
      return;
    }
    dom.pinError.textContent = 'PIN 不正确，请重试';
    dom.pinError.hidden = false;
    sessionStorage.removeItem('fs_pin');
  } catch {
    dom.pinError.textContent = '网络错误，请重试';
    dom.pinError.hidden = false;
  }
}

/**
 * 返回角色选择层（PIN 弹层的"返回"、主界面的"切换角色"共用）。
 * 清掉已存的 PIN（下次进来要重新输入），停掉主界面轮询，
 * 重新走一遍"角色 → PIN"流程。
 */
function backToRoleSelection() {
  sessionStorage.removeItem('fs_pin');
  stopApp();
  dom.pinOverlay.hidden = true;
  dom.roleOverlay.hidden = false;
  dom.pinInput.value = '';
  dom.pinError.hidden = true;
}

/** 停掉主界面的轮询定时器（切换角色时避免 setInterval 叠加） */
let appTimers = [];
function stopApp() {
  appTimers.forEach(clearInterval);
  appTimers = [];
}

// ---------------------------------------------------------------- 保存目录自选

/** 常见目录快捷项：安卓走共享存储，桌面走用户目录 */
function quickDirs() {
  const android = /Android/i.test(navigator.userAgent || '');
  return android
    ? ['/storage/emulated/0/Download', '/storage/emulated/0/Documents', '/sdcard/Download']
    : [ // 桌面：当前目录已在输入框里，这里补几个常用备选
        (window.__currentDir || ''),
      ].filter(Boolean);
}

/** 打开目录编辑器（预填当前目录 + 快捷项） */
function openDirEditor() {
  dom.dirInput.value = window.__currentDir || '';
  dom.dirQuick.innerHTML = '';
  quickDirs().forEach((d) => {
    if (!d) return;
    const chip = document.createElement('button');
    chip.className = 'btn ghost small dir-chip';
    chip.textContent = d;
    chip.addEventListener('click', () => { dom.dirInput.value = d; });
    dom.dirQuick.appendChild(chip);
  });
  dom.dirEditor.hidden = false;
  dom.dirInput.focus();
}

/** 保存新目录：POST /api/dir → 刷新文件列表 */
async function saveDir() {
  const dir = dom.dirInput.value.trim();
  if (!dir) { dom.dirEditor.hidden = true; return; }
  try {
    const res = await fsFetch('/api/dir', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ dir }),
    });
    const data = await res.json();
    if (data.ok) {
      dom.dirEditor.hidden = true;
      loadInfo();          // 刷新"收到的文件保存在"提示
      loadFiles();         // 新目录的文件列表
    } else {
      showToast(data.detail || '目录保存失败', 'err');
    }
  } catch {
    showToast('网络错误，目录保存失败', 'err');
  }
}

/** 通用 toast 提示（替代 alert —— 安卓 WebView 不支持 alert） */
function showToast(message, kind = '') {
  dom.doneToast.textContent = message;
  dom.doneToast.className = `done-toast ${kind}`.trim();
  dom.doneToast.hidden = false;
  clearTimeout(showToast._timer);
  showToast._timer = setTimeout(() => { dom.doneToast.hidden = true; }, 3000);
}

// ---------------------------------------------------------------- PIN 修改

/** 打开 PIN 编辑器（内联，不用 prompt —— 安卓 WebView 不支持 prompt） */
function openPinEditor() {
  dom.pinCurrent.textContent = window.__currentPin || '—';
  dom.pinNew.value = '';
  dom.pinEditor.hidden = false;
  dom.pinNew.focus();
}

/** 保存新 PIN */
async function savePin() {
  const pin = dom.pinNew.value.trim();
  if (!/^\d{6}$/.test(pin)) {
    showToast('PIN 必须是 6 位数字', 'err');
    return;
  }
  try {
    const res = await fsFetch('/api/pin/set', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ pin }),
    });
    const data = await res.json();
    if (data.ok) {
      window.__currentPin = data.pin;
      dom.pinDisplay.textContent = data.pin;
      sessionStorage.setItem('fs_pin', data.pin);   // 本机接收端同步用新 PIN
      dom.pinEditor.hidden = true;
      showToast(`PIN 已修改为 ${data.pin}`, 'ok');
    } else {
      showToast(data.detail || 'PIN 修改失败', 'err');
    }
  } catch {
    showToast('网络错误，PIN 修改失败', 'err');
  }
}

// ---------------------------------------------------------------- 本机信息

async function loadInfo() {
  try {
    const res = await fsFetch('/api/info');
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    const info = await res.json();

    dom.hostLabel.textContent = `本机：${info.hostname} · 端口 ${info.port}`;
    dom.dirLabel.textContent = `收到的文件保存在：${info.download_dir}`;
    window.__currentDir = info.download_dir;   // 目录编辑器预填

    // Android：读取本机热点 SSID 和密码，显示在首页
    if (isAndroid()) {
      invoke('get_hotspot_info').then((info) => {
        if (info && info.enabled && info.ssid) {
          dom.hotspotInfo.hidden = false;
          dom.hotspotSsid.textContent = `名称：${info.ssid}`;
          dom.hotspotPwd.textContent = `密码：${info.password || '（未设置）'}`;
        }
      }).catch(() => {});
    }

    if (!info.urls.length) {
      dom.addressList.innerHTML =
        '<div class="empty">没检测到局域网地址。请确认热点已开启，且本机已连上该热点。</div>';
      dom.qrToggle.hidden = true;   // 没有地址就没有可扫的码
      return;
    }

    // 全部地址都列出来。热点环境下第一个不一定是对的
    //（比如电脑同时插着网线和开着热点），所以让用户自己挑。
    dom.addressList.innerHTML = '';
    info.urls.forEach((url, index) => {
      const row = document.createElement('div');
      row.className = 'addr-row' + (index === 0 ? ' primary' : '');

      const tag = document.createElement('span');
      tag.className = 'tag';
      tag.textContent = index === 0 ? '优先' : `备选${index}`;

      const link = document.createElement('span');
      link.className = 'addr-url';
      link.textContent = url;
      link.title = '点击全选，长按复制';

      const copy = document.createElement('button');
      copy.className = 'btn ghost small';
      copy.textContent = '复制';
      copy.addEventListener('click', (event) => {
        event.stopPropagation();   // 别让点击复制按钮时也触发"切换二维码"
        copyText(url, copy);
      });

      // 点击整行：把二维码切换成这个地址（手机扫码前先确认扫的是对的地址）
      row.addEventListener('click', () => {
        dom.addressList.querySelectorAll('.addr-row').forEach((r) => r.classList.remove('primary'));
        row.classList.add('primary');
        renderQR(url);
      });

      row.append(tag, link, copy);
      dom.addressList.appendChild(row);
    });

    // 默认显示第一个地址的二维码
    if (info.urls.length) renderQR(info.urls[0]);
  } catch (err) {
    dom.hostLabel.textContent = '无法连接到本机服务';
    dom.addressList.innerHTML = `<div class="empty">获取信息失败：${err.message}</div>`;
    dom.qrToggle.hidden = true;   // 拿不到地址就没必要显示二维码开关
  }
}

// ---------------------------------------------------------------- 二维码

/**
 * 把文本编码成二维码并画到 canvas 上。
 *
 * 为什么用 canvas 而不是 <img>：矩阵是 0/1 二维数组，canvas 逐格 fillRect
 * 最直接，还能在高 DPI 屏上按设备像素比放大，画出来不发虚。
 *
 * 为什么必须留 4 模块宽的"静区"（白边）：扫码枪靠静区里的白来定位二维码的
 * 边界，码贴到边上的话经常扫不出来。
 */
function renderQR(text) {
  try {
    const matrix = QRCode.encodeText(text);
    const quiet = 4;                       // 静区宽度（模块数）
    const total = matrix.length + quiet * 2;

    const canvas = dom.qrCanvas;
    const dpr = window.devicePixelRatio || 1;
    const cssSize = 200;
    canvas.width = cssSize * dpr;
    canvas.height = cssSize * dpr;
    const ctx = canvas.getContext('2d');
    ctx.scale(dpr, dpr);

    const cell = cssSize / total;          // 每个模块的像素边长
    ctx.fillStyle = '#ffffff';
    ctx.fillRect(0, 0, cssSize, cssSize);  // 先铺白底（静区）
    ctx.fillStyle = '#000000';

    for (let y = 0; y < matrix.length; y++) {
      for (let x = 0; x < matrix.length; x++) {
        if (matrix[y][x]) {
          ctx.fillRect((x + quiet) * cell, (y + quiet) * cell, cell, cell);
        }
      }
    }
  } catch (err) {
    // 地址超长（超过版本 10 容量）时画不出码，至少给用户一句人话
    const ctx = dom.qrCanvas.getContext('2d');
    ctx.fillStyle = '#ffffff';
    ctx.fillRect(0, 0, 200, 200);
    ctx.fillStyle = '#f0616d';
    ctx.font = '13px sans-serif';
    ctx.textAlign = 'center';
    ctx.fillText('此地址太长，无法生成二维码', 100, 95);
    ctx.fillText('请直接复制地址给对端设备', 100, 115);
  }
}

/**
 * 复制文本。navigator.clipboard 只在 HTTPS 或 localhost 下可用，
 * 而热点场景是 http://192.168.x.x —— 属于"非安全上下文"，会直接失败。
 * 所以必须准备 document.execCommand 这个老办法兜底。
 */
async function copyText(text, btn) {
  const original = btn.textContent;
  try {
    if (navigator.clipboard && window.isSecureContext) {
      await navigator.clipboard.writeText(text);
    } else {
      const ta = document.createElement('textarea');
      ta.value = text;
      ta.setAttribute('readonly', '');
      ta.style.cssText = 'position:fixed;top:-1000px;opacity:0';
      document.body.appendChild(ta);
      ta.select();
      const ok = document.execCommand('copy');
      document.body.removeChild(ta);
      if (!ok) throw new Error('execCommand 也失败了');
    }
    btn.textContent = '已复制';
  } catch {
    // 两条路都失败时，退化成"提示用户手动选"
    btn.textContent = '请手动复制';
  }
  setTimeout(() => { btn.textContent = original; }, 1600);
}

// ---------------------------------------------------------------- 文件队列

function addFiles(fileList) {
  const files = Array.from(fileList || []);
  if (!files.length) return;

  // 按"文件名 + 大小"去重，防止用户误操作重复添加同一个文件。
  // 文件夹模式下 file.webkitRelativePath 带着目录结构（"vacation/photo.jpg"）
  for (const file of files) {
    const path = file.webkitRelativePath || '';
    const dup = pending.some((p) => p.file.name === file.name && p.file.size === file.size);
    if (!dup) pending.push({ file, path });
  }

  renderQueue();
  // 清空 input 的 value，否则再次选择同一个文件不会触发 change 事件
  dom.fileInput.value = '';
}

function renderQueue() {
  dom.queue.innerHTML = '';

  pending.forEach((entry, index) => {
    const file = entry.file;
    const item = document.createElement('div');
    item.className = 'queue-item';

    const icon = document.createElement('span');
    icon.textContent = iconOf(file.name);

    const name = document.createElement('span');
    name.className = 'q-name';
    // 文件夹模式下显示相对路径，让用户看清结构
    name.textContent = entry.path || file.name;
    name.title = entry.path || file.name;

    const size = document.createElement('span');
    size.className = 'q-size';
    size.textContent = humanSize(file.size);

    const remove = document.createElement('button');
    remove.className = 'q-remove';
    remove.textContent = '✕';
    remove.title = '移除';
    remove.addEventListener('click', () => {
      pending.splice(index, 1);
      renderQueue();
    });

    item.append(icon, name, size, remove);
    dom.queue.appendChild(item);
  });

  const has = pending.length > 0;
  dom.sendBtn.disabled = !has;
  dom.clearBtn.disabled = !has;
  dom.sendBtn.textContent = has ? `发送 ${pending.length} 个文件` : '发送';
}

// ---------------------------------------------------------------- 上传

// 大文件分块阈值与分片大小。
// 为什么定 8MB：热点 Wi-Fi 传小文件本来就秒完，走分块只会多好几趟请求；
// 只有大文件才值得为"断了能续"付出分块的复杂度。
const CHUNK_THRESHOLD = 8 * 1024 * 1024;
const CHUNK_SIZE = 2 * 1024 * 1024;

/** 生成会话 id（两台设备同时传同名文件也不会互相踩）。 */
function newSessionId() {
  if (crypto.randomUUID) return crypto.randomUUID();
  // 老浏览器兜底：手工拼一个足够随机的十六进制串
  return 'xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx'.replace(/x/g, () =>
    Math.floor(Math.random() * 16).toString(16));
}

/**
 * 报备文件清单：发送数据之前先告诉服务端"我要传这些文件"。
 *
 * 接收方确认前，文件只写进服务端暂存区，不会落盘 downloads ——
 * 同网段的陌生人不能直接往你的文件夹里塞文件。
 * 返回 request_id；失败（服务端不可达等）抛错。
 */
async function requestUpload(entries) {
  // 发送前逐文件算 SHA-256（流式分块，大文件不爆内存）——
  // 接收方确认时服务端复验，传坏的文件直接拒收
  const manifest = [];
  for (const entry of entries) {
    setStatus(`正在计算校验和（${manifest.length + 1}/${entries.length}）…`);
    manifest.push({
      name: entry.file.name,
      size: entry.file.size,
      sha256: await SHA256.fileHex(entry.file, (p) => {
        // 显示哈希计算进度（大文件不卡 UI）
        setStatus(`正在计算校验和（${manifest.length + 1}/${entries.length}）… ${Math.round(p * 100)}%`);
      }),
      // 文件夹传输的相对路径（"vacation/photo.jpg"）；单文件为空
      path: entry.path || undefined,
    });
  }
  const res = await fsFetch('/api/upload/request', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ files: manifest }),
  });
  if (!res.ok) throw new Error(`报备失败（HTTP ${res.status}）`);
  const data = await res.json();
  // 记录自建 request_id，轮询时不显示自己的报备（服务器不会收到自己发的文件）
  selfRequestIds.add(data.request_id);
  return data.request_id;
}

/** 本机发出的报备请求 ID 集合（轮询时过滤掉自己创建的） */
const selfRequestIds = new Set();

/** 单发上传（小文件快路径）：数据进暂存区，等接收方确认。 */
function sendSingle(file, path, requestId, onProgress) {
  return new Promise((resolve, reject) => {
    const form = new FormData();
    form.append('request', requestId);
    // 文件夹文件用"路径扁平化名"暂存（"/" → "__"），避免暂存区里
    // 不同目录的同名文件互相覆盖；落地时服务端按 manifest 的 path 还原结构
    const stagedName = path ? path.split('/').join('__') : file.name;
    form.append('files', file, stagedName);

    const xhr = new XMLHttpRequest();
    xhr.timeout = 0;   // 热点传大文件很慢，不设超时，交给 error 事件处理断连
    xhr.open('POST', '/api/upload');
    xhr.setRequestHeader('x-pin', currentPin());   // PIN 门禁

    xhr.upload.addEventListener('progress', (event) => {
      if (event.lengthComputable) onProgress(event.loaded);
    });

    xhr.addEventListener('load', () => {
      if (xhr.status >= 200 && xhr.status < 300) resolve(JSON.parse(xhr.responseText));
      else reject(new Error(`HTTP ${xhr.status}`));
    });
    xhr.addEventListener('error', () => reject(new Error('网络错误：连接中断')));
    xhr.addEventListener('abort', () => reject(new Error('已取消')));
    xhr.send(form);
  });
}

/**
 * 分块上传（大文件慢路径，支持断点续传）。
 *
 * 流程：
 *   1. 向 /api/upload/status 问一次"哪些分片服务端已经有了"
 *      —— 重试、页面刷新后重新加入传输，都靠这一步跳过已有分片
 *   2. 缺的分片逐个上传（XHR，单片失败重试 3 次）
 *   3. 全到齐后调 /api/upload/commit 拼接（服务端会校验报备请求
 *      是否已被接收方确认，未确认不放行）
 *
 * onProgress(deltaBytes)：当前文件已上传的字节数，用于算整体百分比。
 */
async function sendChunked(file, path, requestId, onProgress) {
  // 会话：localStorage 里可能留着上次没传完的（页面刷新/断线重连）
  let session = null;
  try { session = localStorage.getItem(sessionKey(file, path)); } catch { /* 隐私模式可能禁用 */ }

  let received = [];
  if (session) {
    try {
      const res = await fsFetch(`/api/upload/status?session=${encodeURIComponent(session)}`);
      if (res.ok) {
        const st = await res.json();
        received = st.received;
      }
    } catch { /* 服务端重启导致会话丢失，就当全新开始 */ }
  }
  if (!session) {
    session = newSessionId();
    try { localStorage.setItem(sessionKey(file, path), session); } catch { /* 忽略 */ }
  }

  const total = Math.ceil(file.size / CHUNK_SIZE);

  for (let index = 0; index < total; index++) {
    if (received.includes(index)) continue;   // 服务端已有，跳过 —— 这就是续传

    const blob = file.slice(index * CHUNK_SIZE, Math.min((index + 1) * CHUNK_SIZE, file.size));
    const form = new FormData();
    form.append('session', session);
    form.append('request', requestId);          // 报备请求（confirm 门禁）
    form.append('filename', file.name);
    form.append('path', path || '');           // 文件夹传输的相对路径
    form.append('size', String(file.size));
    form.append('index', String(index));
    form.append('total', String(total));
    form.append('chunk', blob, `${file.name}.part${index}`);

    // 单片重试 3 次：热点信号抖动是常态，一片失败不代表整文件失败
    let uploaded = false;
    let lastErr = null;
    for (let attempt = 1; attempt <= 3 && !uploaded; attempt++) {
      try {
        await new Promise((resolve, reject) => {
          const xhr = new XMLHttpRequest();
          xhr.timeout = 0;
          xhr.open('POST', '/api/upload/chunk');
          xhr.setRequestHeader('x-pin', currentPin());   // PIN 门禁
          xhr.upload.addEventListener('progress', (event) => {
            if (event.lengthComputable) {
              // 已上传字节 = 前面整片 + 本片进度
              onProgress(index * CHUNK_SIZE + event.loaded);
            }
          });
          xhr.addEventListener('load', () => {
            if (xhr.status >= 200 && xhr.status < 300) resolve();
            else reject(new Error(`HTTP ${xhr.status}`));
          });
          xhr.addEventListener('error', () => reject(new Error('网络错误')));
          xhr.addEventListener('timeout', () => reject(new Error('超时')));
          xhr.send(form);
        });
        uploaded = true;
      } catch (err) {
        lastErr = err;
        if (attempt < 3) await new Promise((r) => setTimeout(r, 800 * attempt));
      }
    }
    if (!uploaded) throw new Error(`分片 ${index} 上传失败：${lastErr.message}`);
  }

  // 全部分片到齐，交给服务端拼接（服务端校验报备请求已确认才放行）
  const form = new FormData();
  form.append('session', session);
  form.append('filename', file.name);
  form.append('size', String(file.size));
  form.append('total', String(total));
  const res = await fsFetch('/api/upload/commit', { method: 'POST', body: form });
  if (!res.ok) {
    throw new Error(`拼接失败：${extractDetail(await res.text())}`);
  }
  const data = await res.json();

  // 传完了，清掉会话记录（下次同名新文件是全新传输）
  try { localStorage.removeItem(sessionKey(file, path)); } catch { /* 忽略 */ }
  return data;
}

/** localStorage 键：按"文件名+大小+路径"记住会话，页面刷新后能续传。 */
function sessionKey(file, path) {
  return `fs_chunk_${file.name}_${file.size}_${path || ''}`;
}

async function sendFiles() {
  if (!pending.length) return;

  // 先验证 PIN（避免算 SHA-256 期间 UI 卡死后才报 403）
  try {
    const check = await fsFetch('/api/files');
    if (!check.ok) {
      setStatus('❌ PIN 无效，请先修改 PIN 或重新输入', 'err');
      return;
    }
  } catch {
    setStatus('❌ 网络错误，无法发送', 'err');
    return;
  }

  const entries = pending.slice();          // 拷一份，避免传输中用户又改了队列
  const files = entries.map((e) => e.file);
  const totalBytes = files.reduce((sum, f) => sum + f.size, 0);
  pending = [];
  renderQueue();

  dom.sendBtn.disabled = true;
  dom.clearBtn.disabled = true;
  dom.progressWrap.hidden = false;
  setProgress(0, '');
  setStatus(`正在报备 ${files.length} 个文件…`);

  const startedAt = Date.now();
  let doneBytes = 0;
  const failed = [];

  // 第一步：报备（服务端建待确认清单；文件夹文件带相对路径）
  let requestId;
  try {
    requestId = await requestUpload(entries);
  } catch (err) {
    setStatus(`❌ 报备失败：${err.message}`, 'err');
    entries.forEach((e) => pending.push(e));
    renderQueue();
    dom.sendBtn.disabled = false;
    dom.clearBtn.disabled = false;
    dom.progressWrap.hidden = true;
    return;
  }

  setStatus(`报备完成，等待对方确认…（共 ${humanSize(totalBytes)}）`);

  for (const entry of entries) {
    const file = entry.file;
    try {
      if (file.size >= CHUNK_THRESHOLD) {
        setStatus(`正在分块上传 ${entry.path || file.name}（大文件，支持断点续传）…`);
        await sendChunked(file, entry.path, requestId, (delta) => {
          const ratio = (doneBytes + delta) / totalBytes;
          const elapsed = Math.max((Date.now() - startedAt) / 1000, 0.2);
          setProgress(ratio, `${humanSpeed(delta / elapsed)}`);
        });
      } else {
        setStatus(`正在发送 ${entry.path || file.name}…`);
        await sendSingle(file, entry.path, requestId, (delta) => {
          const ratio = (doneBytes + delta) / totalBytes;
          const elapsed = Math.max((Date.now() - startedAt) / 1000, 0.2);
          setProgress(ratio, `${humanSpeed(delta / elapsed)}`);
        });
      }
      doneBytes += file.size;
    } catch (err) {
      // 单个失败不拖垮整批：记下来，最后统一告诉用户
      failed.push({ file, message: err.message });
    }
  }

  if (failed.length) {
    setStatus(`❌ ${failed.length} 个文件发送失败：${failed.map((f) => f.file.name).join('、')}`
      + `（${failed[0].message}）`, 'err');
    // 失败的放回队列，用户可以直接再点发送（已传的分片不会白传）
    failed.forEach((f) => pending.push(f.file));
    renderQueue();
    dom.sendBtn.disabled = false;
    dom.clearBtn.disabled = false;
  } else {
    setProgress(1, '完成');
    setStatus(`✅ 已发送 ${files.length} 个文件，等待对方确认后保存`, 'ok');
    // 文件已在暂存区，等对方点"接受"才落盘 —— 完成提示要说明这一点
    showDoneToast(`${files.length} 个文件已传给对方，等待确认接收`);
  }

  loadFiles();                        // 刷新下方列表（接收方确认后会再刷一次）
  setTimeout(() => { dom.progressWrap.hidden = true; }, 2500);
}

/** 后端报错时把 detail 字段取出来给用户看，比一串 HTML 友好。 */
function extractDetail(text) {
  try {
    const data = JSON.parse(text);
    if (data && data.detail) return String(data.detail);
  } catch { /* 不是 JSON 就返回通用提示 */ }
  return '服务器返回了异常';
}

function setProgress(ratio, extra) {
  const percent = Math.max(0, Math.min(1, ratio)) * 100;
  dom.progressFill.style.width = `${percent}%`;
  dom.progressText.textContent = extra ? `${percent.toFixed(0)}% · ${extra}` : `${percent.toFixed(0)}%`;
  // 速度显示
  if (extra) {
    dom.speedText.hidden = false;
    dom.speedText.textContent = extra;
  } else {
    dom.speedText.hidden = true;
  }
  // 流光动画：传输中加 transferring class，完成后移除
  if (ratio > 0 && ratio < 1) {
    dom.progressFill.classList.add('transferring');
  } else {
    dom.progressFill.classList.remove('transferring');
  }
}

// ---------------------------------------------------------------- 已收到文件列表

async function loadFiles() {
  try {
    const res = await fsFetch('/api/files');
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    const data = await res.json();

    dom.fileCount.textContent = String(data.count);

    if (!data.files.length) {
      dom.fileList.innerHTML = '<div class="empty">还没有文件</div>';
      return;
    }

    dom.fileList.innerHTML = '';
    data.files.forEach((file, index) => {
      const row = document.createElement('div');
      row.className = 'file-row';
      // 交错淡入：每项延迟 50ms
      row.style.animationDelay = `${index * 50}ms`;

      const icon = document.createElement('span');
      icon.className = 'f-icon';
      icon.textContent = iconOf(file.name);

      const body = document.createElement('div');
      body.className = 'f-body';

      const name = document.createElement('div');
      name.className = 'f-name';
      name.textContent = file.name;
      name.title = file.name;

      const meta = document.createElement('div');
      meta.className = 'f-meta';
      meta.textContent = `${file.size_text} · ${timeAgo(file.mtime)}`;

      body.append(name, meta);

      // 用普通 <a download> 而不是 fetch，浏览器才会弹出"保存文件"，
      // 手机端才能把文件存进相册/文件 App。
      const link = document.createElement('a');
      link.className = 'btn ghost small';
      link.textContent = '下载';
      link.href = `/download/${encodeURIComponent(file.name)}`;
      link.setAttribute('download', file.name);

      row.append(icon, body, link);
      dom.fileList.appendChild(row);
    });
  } catch (err) {
    dom.fileList.innerHTML = `<div class="empty">加载失败：${err.message}</div>`;
  }
}

// ---------------------------------------------------------------- 接收确认

/**
 * 轮询待确认请求：同网段有人报备文件给你时，横幅提示"接受/拒绝"。
 * 接受 → 文件从暂存区落盘 downloads；拒绝 → 服务端删除。
 */
async function pollPending() {
  try {
    const res = await fsFetch('/api/upload/requests');
    if (!res.ok) return;
    const data = await res.json();
    const requests = (data.requests || []).filter(r => !selfRequestIds.has(r.id));
    if (!requests.length) {
      if (!dom.pendingBox.hidden) dom.pendingBox.hidden = true;
      return;
    }
    // 只显示最新的一个（多请求排队时逐个处理）
    const req = requests[requests.length - 1];
    dom.pendingCount.textContent = `${req.files.length} 个文件 · ${humanSize(req.total_size)}`;
    dom.pendingNames.textContent = req.files.map((f) => f.name).join('、');
    dom.pendingBox.hidden = false;
    dom.pendingBox.dataset.requestId = req.id;
    // 页面在后台时闪标题，把人叫回来点"接受"
    if (document.visibilityState === 'hidden') flashTitle('📥 有人要传文件给你');
  } catch { /* 轮询失败下次再说 */ }
}

/** 标题闪烁：页面在后台时把用户叫回来。恢复可见即停。 */
let titleTimer = null;
const BASE_TITLE = document.title;
function flashTitle(text) {
  if (document.visibilityState !== 'hidden' || titleTimer) return;
  let toggle = false;
  titleTimer = setInterval(() => {
    document.title = (toggle = !toggle) ? text : BASE_TITLE;
  }, 800);
  document.addEventListener('visibilitychange', stopFlashTitle, { once: true });
}
function stopFlashTitle() {
  if (titleTimer) {
    clearInterval(titleTimer);
    titleTimer = null;
    document.title = BASE_TITLE;
  }
}

/** 接收方确认：接受 → 落盘并刷新列表；拒绝 → 服务端删除。 */
async function answerPending(accept) {
  const id = dom.pendingBox.dataset.requestId;
  if (!id) return;
  try {
    const res = await fsFetch('/api/upload/confirm', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ request_id: id, accept }),
    });
    if (!res.ok) {
      setStatus(`确认失败（HTTP ${res.status}）`, 'err');
      return;
    }
    const data = await res.json();
    dom.pendingBox.hidden = true;
    stopFlashTitle();
    if (accept) {
      if (data.corrupted && data.corrupted.length) {
        // 哈希校验失败的文件已被服务端丢弃，如实告知
        setStatus(`⚠️ ${data.corrupted.length} 个文件校验失败已丢弃：${data.corrupted.join('、')}`, 'err');
        showDoneToast(`${data.landed.length} 个文件已保存，${data.corrupted.length} 个损坏已丢弃`);
      } else {
        setStatus(`✅ 已接收 ${data.landed.length} 个文件`, 'ok');
        showDoneToast(`${data.landed.length} 个文件已保存到 downloads`);
      }
    } else {
      setStatus('已拒绝该文件请求', 'warn');
    }
    loadFiles();   // 落盘了，刷新列表
    pollPending(); // 还有别的请求就接着显示
  } catch (err) {
    setStatus(`确认失败：${err.message}`, 'err');
  }
}

// ---------------------------------------------------------------- 完成通知

/**
 * 传输完成提示。优先级：
 *   1. 系统通知 —— http://局域网地址是"非安全上下文"，大多数浏览器禁用
 *      Notification API，所以这里能弹就弹，不能弹自动降级
 *   2. 应用内 toast —— 页面可见时最直观
 *   3. 标题闪烁 —— 页面在后台时把人叫回来
 */
function showDoneToast(message) {
  dom.doneToast.textContent = message;
  dom.doneToast.hidden = false;
  setTimeout(() => { dom.doneToast.hidden = true; }, 5000);

  if ('Notification' in window && Notification.permission === 'granted') {
    try {
      new Notification('File Shell', { body: message });
      return;
    } catch { /* 忽略，走兜底 */ }
  }
  if ('Notification' in window && Notification.permission === 'default') {
    // 首次发送时请求一次权限（被浏览器拒绝就永远不再问）
    Notification.requestPermission().then((p) => {
      if (p === 'granted') {
        try { new Notification('File Shell', { body: message }); } catch { /* 兜底 */ }
      }
    });
  }
  if (document.visibilityState === 'hidden') flashTitle('✅ 传输完成');
}

// ---------------------------------------------------------------- 剪贴板文本

/** 发送方：POST 文本到服务端，接收方页面轮询看到。 */
async function sendClipboardText() {
  const text = dom.clipInput.value;
  if (!text.trim()) {
    setStatus('文本是空的', 'warn');
    return;
  }
  try {
    const res = await fsFetch('/api/clipboard/send', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ text }),
    });
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    dom.clipInput.value = '';
    setStatus('✅ 文本已发送', 'ok');
  } catch (err) {
    setStatus(`❌ 发送失败：${err.message}`, 'err');
  }
}

/**
 * 接收方：轮询剪贴板文本，mtime 变化就弹新卡片。
 * 文本不做暂存/确认（confirm 机制主要防文件塞垃圾，文本轻量直传）。
 */
let lastClipMtime = 0;
async function pollClipboard() {
  try {
    const res = await fsFetch('/api/clipboard');
    if (!res.ok) return;
    const data = await res.json();
    if (data.mtime && data.mtime !== lastClipMtime) {
      lastClipMtime = data.mtime;
      dom.clipIncoming.value = data.text;
      dom.clipIncomingBox.hidden = false;
      if (document.visibilityState === 'hidden') flashTitle('📋 收到文本');
    }
  } catch { /* 轮询失败下次再说 */ }
}

// ---------------------------------------------------------------- 拖拽

function bindDragDrop() {
  let depth = 0;   // 计数器：dragenter/dragleave 会在子元素间反复触发，靠它判断真正离开

  const isFileDrag = (event) =>
    Array.from(event.dataTransfer?.types || []).includes('Files');

  dom.dropzone.addEventListener('dragenter', (event) => {
    if (!isFileDrag(event)) return;
    event.preventDefault();
    depth++;
    dom.dropzone.classList.add('hover');
    dom.dropHint.hidden = false;
  });

  dom.dropzone.addEventListener('dragover', (event) => {
    if (!isFileDrag(event)) return;
    // 必须 preventDefault，否则浏览器不会把这里当成合法的放置目标
    event.preventDefault();
    event.dataTransfer.dropEffect = 'copy';
  });

  dom.dropzone.addEventListener('dragleave', (event) => {
    if (!isFileDrag(event)) return;
    event.preventDefault();
    depth = Math.max(0, depth - 1);
    if (depth === 0) {
      dom.dropzone.classList.remove('hover');
      dom.dropHint.hidden = true;
    }
  });

  dom.dropzone.addEventListener('drop', (event) => {
    if (!isFileDrag(event)) return;
    event.preventDefault();          // 关键：阻止浏览器直接打开这个文件
    depth = 0;
    dom.dropzone.classList.remove('hover');
    dom.dropHint.hidden = true;
    addFiles(event.dataTransfer.files);
  });

  // 拖到页面其它地方松手时，浏览器会直接导航到那个文件（等于打开它），
  // 这里全局拦一下，避免用户误操作后页面被替换掉。
  ['dragover', 'drop'].forEach((type) => {
    window.addEventListener(type, (event) => {
      if (event.target === dom.dropzone || dom.dropzone.contains(event.target)) return;
      event.preventDefault();
    });
  });

  // 手机 Safari 不支持拖拽，但不影响点击选择，所以这里不用做特殊处理
}

// ---------------------------------------------------------------- 事件绑定

function bindEvents() {
  dom.fileInput.addEventListener('change', (event) => addFiles(event.target.files));
  dom.sendBtn.addEventListener('click', sendFiles);
  dom.refreshBtn.addEventListener('click', loadFiles);

  // 二维码展开/收起：展开后隐藏开关（避免两个按钮抢同一块区域）
  dom.qrToggle.addEventListener('click', () => {
    dom.qrBlock.hidden = false;
    dom.qrToggle.hidden = true;
  });
  dom.qrClose.addEventListener('click', () => {
    dom.qrBlock.hidden = true;
    dom.qrToggle.hidden = false;
  });

  dom.clearBtn.addEventListener('click', () => {
    pending = [];
    renderQueue();
    setStatus('');
  });

  // 文件夹整体传输：webkitdirectory 选出整个目录，文件自带 webkitRelativePath
  dom.folderBtn.addEventListener('click', () => dom.folderInput.click());
  dom.folderInput.addEventListener('change', (event) => {
    addFiles(event.target.files);
    dom.folderInput.value = '';
  });

  // 剪贴板文本：发送 + 复制收到的
  dom.clipSend.addEventListener('click', sendClipboardText);
  dom.clipCopy.addEventListener('click', async () => {
    const text = dom.clipIncoming.value;
    try {
      if (navigator.clipboard && window.isSecureContext) {
        await navigator.clipboard.writeText(text);
      } else {
        // http 非安全上下文：execCommand 兜底（与地址复制同款）
        const ta = document.createElement('textarea');
        ta.value = text;
        ta.style.cssText = 'position:fixed;top:-1000px;opacity:0';
        document.body.appendChild(ta);
        ta.select();
        document.execCommand('copy');
        document.body.removeChild(ta);
      }
      setStatus('✅ 已复制到剪贴板', 'ok');
    } catch {
      setStatus('复制失败，请手动选择文本复制', 'warn');
    }
  });

  // Ctrl/Cmd + Enter 快捷发送
  document.addEventListener('keydown', (event) => {
    if ((event.ctrlKey || event.metaKey) && event.key === 'Enter') {
      if (!dom.sendBtn.disabled) sendFiles();
    }
  });

  // 接收方确认：接受 / 拒绝
  dom.pendingAccept.addEventListener('click', () => answerPending(true));
  dom.pendingReject.addEventListener('click', () => answerPending(false));

  // PIN 输入：按钮 + 回车提交
  dom.pinSubmit.addEventListener('click', submitPin);
  dom.pinInput.addEventListener('keydown', (event) => {
    if (event.key === 'Enter') submitPin();
  });
  // PIN 弹层"返回"：退回角色选择
  dom.pinBack.addEventListener('click', backToRoleSelection);
  // 主界面"切换角色"：回到角色选择重新走流程
  dom.switchRoleBtn.addEventListener('click', backToRoleSelection);
  // 保存目录自选：打开编辑器 / 保存 / 取消
  dom.dirChangeBtn.addEventListener('click', openDirEditor);
  dom.dirSave.addEventListener('click', saveDir);
  dom.dirCancel.addEventListener('click', () => { dom.dirEditor.hidden = true; });
  dom.dirInput.addEventListener('keydown', (event) => {
    if (event.key === 'Enter') saveDir();
  });
  // PIN 修改
  dom.pinChangeBtn.addEventListener('click', openPinEditor);
  dom.pinSave.addEventListener('click', savePin);
  dom.pinCancel.addEventListener('click', () => { dom.pinEditor.hidden = true; });
  dom.pinNew.addEventListener('keydown', (event) => {
    if (event.key === 'Enter') savePin();
  });

  // 角色选择：服务器端 / 接收端
  dom.roleServer.addEventListener('click', selectServerRole);
  dom.roleReceiver.addEventListener('click', selectReceiverRole);

  // 控制台：展开/收起/清屏
  dom.consoleToggle.addEventListener('click', toggleConsole);
  dom.consoleClose.addEventListener('click', toggleConsole);
  dom.consoleClear.addEventListener('click', () => {
    dom.consoleBody.innerHTML = '';
    consoleTotal = -1;
  });

  // 页面从后台切回来时刷新列表——对方刚传完文件，
  // 用户切回这个标签页就该看到新文件，而不是旧数据。
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'visible') {
      stopFlashTitle();
      loadFiles();
      pollPending();
    }
  });

  bindDragDrop();
}

// ---------------------------------------------------------------- 控制台日志

/** 轮询日志：2 秒拉一次 /api/logs，只追加新行（不重绘全部） */
let consoleTotal = -1;   // 上次拉到的总行数（-1 = 还没拉过）
let consoleOpen = false; // 面板是否展开

async function pollConsole() {
  if (!consoleOpen) return;
  try {
    const res = await fetch('/api/logs');
    if (!res.ok) return;
    const data = await res.json();
    if (data.total === consoleTotal) return;   // 没变化
    consoleTotal = data.total;

    // 首次拉取：清空 + 全量渲染
    // 后续：只追加新增的行（data.lines 末尾到 total 的部分）
    const lines = data.lines || [];
    if (consoleTotal <= lines.length) {
      // 首次或清屏后：全量
      dom.consoleBody.innerHTML = '';
      lines.forEach((line) => appendConsoleLine(line));
    } else {
      // 增量：只追加 lines 里末尾新增的行
      // lines 是末尾 200 行，如果 total > 200，说明前面有被截断的
      // 简化：每次都全量渲染末尾 200 行（控制台最多显示 200 行，不会卡）
      dom.consoleBody.innerHTML = '';
      lines.forEach((line) => appendConsoleLine(line));
    }
    // 自动滚到底
    dom.consoleBody.scrollTop = dom.consoleBody.scrollHeight;
  } catch { /* 下次再说 */ }
}

/** 追加一行日志（按级别着色） */
function appendConsoleLine(line) {
  const div = document.createElement('div');
  div.className = 'console-line';
  if (line.includes('[ERROR]')) div.classList.add('lvl-error');
  else if (line.includes('[DEBUG]')) div.classList.add('lvl-debug');
  else if (line.includes('[INFO')) div.classList.add('lvl-info');
  div.textContent = line;
  dom.consoleBody.appendChild(div);
}

/** 展开/收起控制台 */
function toggleConsole() {
  consoleOpen = !consoleOpen;
  dom.consolePanel.hidden = !consoleOpen;
  if (consoleOpen) {
    consoleTotal = -1;   // 强制重新拉取
    pollConsole();
    consoleTimer = setInterval(pollConsole, 2000);
  } else {
    if (consoleTimer) { clearInterval(consoleTimer); consoleTimer = null; }
  }
}

let consoleTimer = null;

// ---------------------------------------------------------------- 启动

// UI 先就位（按钮绑定、队列渲染），再过 PIN 门禁，最后加载数据
bindEvents();
renderQueue();

function startApp() {
  stopApp();   // 防止重复进入时轮询叠加
  loadInfo();
  loadFiles();
  pollPending();
  pollClipboard();
  // 每 5 秒轮询一次待确认请求（比文件列表的 8 秒勤一点，确认要尽快看到）
  appTimers.push(setInterval(pollPending, 5000));
  appTimers.push(setInterval(pollClipboard, 5000));
  // 每 8 秒轮询一次文件列表。
  // 更优雅的做法是 WebSocket 推送，但 MVP 阶段轮询足够，
  // 而且代码量少一个数量级，出问题时也好排查。
  appTimers.push(setInterval(loadFiles, 8000));
}

// 先显示角色选择，用户选完角色后再进入对应流程
initPin();
