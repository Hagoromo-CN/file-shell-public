/*
  desktop/preload.js — 预加载脚本

  它是"窗口里的网页"和"Electron 主进程"之间唯一的通道。

  为什么要这一层？
    出于安全，网页里默认不能碰任何系统能力（不能读文件、不能开进程）。
    preload 脚本在网页加载前运行，它有 Node 权限，
    通过 contextBridge 只把【白名单里的几个函数】暴露给网页。
    这样即使页面被注入了恶意脚本，它能做的事也被限制在这几个函数内。

  ⚠️ 绝对不要图省事写成 contextBridge.exposeInMainWorld('api', ipcRenderer)，
     那等于把整个 IPC 通道开放给网页，是 Electron 应用最常见的安全漏洞。
*/

'use strict';

const { contextBridge, ipcRenderer } = require('electron');

contextBridge.exposeInMainWorld('fileShell', {
  /** 桌面端标记：网页据此判断自己是在 Electron 里还是在普通浏览器里 */
  isDesktop: true,

  /** 取当前运行状态（端口、下载目录、系统、版本） */
  getState: () => ipcRenderer.invoke('shell:get-state'),

  /** 用系统文件管理器打开"收到的文件"所在目录 */
  openDownloadDir: () => ipcRenderer.invoke('shell:open-download-dir'),

  /** 重启后端 Python 服务（比如改了代码后想重载） */
  restartServer: () => ipcRenderer.invoke('shell:restart-server'),
});
