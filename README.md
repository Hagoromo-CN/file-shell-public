# File Shell 📁

**局域网跨设备文件互传工具** · `v0.22.0` (preview)
**Cross-Device File Transfer over LAN** · `v0.22.0` (preview)

> 前端已迁移至 React + Vite + Tailwind CSS（组件化）。

> 本文档为中文版；英文版见下方 [English](#english) 章节。

File Shell 通过自建热点组建微型局域网，使任意两台设备之间实现零安装的
文件与文本互传。发送端运行本工具（或使用安装包），接收端仅需任意现代
浏览器——无需安装、无需账号、不经过任何外部服务器，全部数据仅在本机
与对端设备之间流动。

支持平台：Windows / macOS / Linux（桌面端）、Android / iOS（浏览器接收端）。

---

## 🎯 设计目标

| 目标 | 实现方式 |
|---|---|
| 📱 接收端零安装 | 纯网页前端，任何现代浏览器可用 |
| 🔒 无外部依赖 | 热点直连局域网，数据不经过公网服务器 |
| 📦 大文件可靠传输 | 分片通道 + 断点续传 + 完整性校验 |
| 🛡️ 受控访问 | PIN 门禁 + 接收方确认机制 |
| 💻 跨平台分发 | Rust 单二进制 + NSIS 安装包（Windows） |

## ✨ 功能特性

- 🔐 **PIN 门禁**：全部数据接口要求 6 位 PIN（`x-pin` 请求头），接入控制
  与操作权限分离；服务端 PIN 持久化，重启不变，便于当面分享
- ♻️ **断点续传**：大文件（≥8MB）走 2MB 分片通道；分片独立落盘、状态可查，
  页面刷新或断线重连后自动跳过已收分片；单片失败自动重试
- ✅ **接收方确认**：发送前报备清单，数据进入暂存区；接收方确认接受后
  文件方可落盘——同网段未授权者无法向本机投放文件
- 🔏 **SHA-256 完整性校验**：Web Worker + hash-wasm 增量计算哈希（峰值内存 = 分片大小，与文件大小无关），
  服务端拼接后复验，损坏文件拒收并回报清单
- 📋 **剪贴板文本互传**：文本直传（≤64KB），轮询回读
- 🎚️ **下载侧 Range 支持**：206 Partial Content，满足 iOS Safari 分段下载
- 🔔 **传输完成通知**：应用内提示 + 系统通知（非安全上下文自动降级）+
  后台标题闪烁
- 🌊 **流式 I/O**：上传、下载、哈希计算全程分块处理，峰值内存与文件大小无关
- 🏠 **纯本地资源**：CSS / JS 全部本地生成，无 CDN 依赖，
  热点无外网场景可用
- 📝 **结构化日志**：HTTP 请求（method / path / status / 耗时）、错误、
  调试日志落盘到 `.logs/`；设 `FILE_SHELL_DEBUG=1` 开启详细模式

## 🏛️ 架构

```
        ┌──────────────────────┐          ┌──────────────────────┐
        │   设备 A（服务器端）  │          │   设备 B（客户端）    │
        │                      │          │                      │
        │  Rust + axum         │  ◄─────► │  浏览器               │
        │  - 提供网页           │   HTTP   │  - 输入地址连接        │
        │  - 接收文件           │          │  - 上传文件           │
        │  - 发送文件           │          │  - 下载文件           │
        └──────────────────────┘          └──────────────────────┘
              Tauri 桌面壳（可选）             无需安装任何软件
```

| 层 | 选型 | 说明 |
|---|---|---|
| 后端 | **Rust + axum + tokio** | 单一二进制，可直接嵌入 Tauri，桌面与移动端复用同一套代码 |
| 前端 | **React 19 + Vite + Tailwind CSS** | 组件化 UI，类型安全，Vite 构建产物由 Rust `include_dir!` 内嵌 |
| 桌面壳 | **Tauri 2** | 系统 WebView（WebView2 / WKWebView / WebKitGTK） |
| 安装器 | NSIS（Windows） | currentUser 模式免管理员，自动引导 WebView2 运行时 |

## 🛡️ 安全模型

| 机制 | 说明 |
|---|---|
| 🔐 PIN 门禁 | 除 `/api/info`、`/api/pin`、`/api/hotspot`、`/api/logs` 外，全部数据接口要求 `x-pin` 头；CSPRNG 生成、常量时间比较、按 IP 限流（5 次失败锁 60s） |
| 🔀 路由切分 | localhost HTTP 暴露全部接口（WebView 用）；external 端口仅暴露免鉴权接口，数据端点不在 external 上 |
| 🔒 下载 token | `/api/download-token` 需 PIN，token 绑定文件名、CSPRNG 生成、5 分钟有效、一次性消费 |
| ✅ 接收方确认 | 无报备的上传直接 400；commit 前校验确认状态，未确认返回 403 |
| 🚫 路径穿越防护 | `safe_name()` 剥离目录段 / 过滤非法字符 / Windows 保留名 / NFC 归一化；`resolve_inside()` 第二层词法校验 |
| 🔏 完整性校验 | SHA-256 发送方计算、服务端复验，损坏文件拒收丢弃 |
| 🆔 会话标识白名单 | 分片与报备标识仅允许十六进制与连字符，堵路径穿越 |

## 🌐 HTTP API

除 `/api/info`、`/api/pin` 外，均需 `x-pin` 请求头。

| 方法 | 路径 | 说明 |
|---|---|---|
| 📄 GET | `/` | 前端页面 |
| 🎨 GET | `/static/{path}` | 静态资源（css / js） |
| ℹ️ GET | `/api/info` | 本机信息（主机名 / 端口 / 可访问地址 / 存放目录） |
| 🔑 GET | `/api/pin` | 当前 PIN（引导用） |
| 📋 GET | `/api/files` | 已接收文件列表（时间倒序） |
| 📤 POST | `/api/upload` | 单文件上传（先报备，进暂存区，确认后落盘） |
| 🧩 POST | `/api/upload/chunk` | 分片上传（request / session / filename / path / size / index / total + chunk） |
| 🔍 GET | `/api/upload/status?session=` | 分片进度查询（断点续传依据） |
| ✅ POST | `/api/upload/commit` | 全片到齐后校验拼接（要求接收方已确认） |
| 📝 POST | `/api/upload/request` | 报备文件清单（名称 / 大小 / SHA-256 / 相对路径） |
| 👀 GET | `/api/upload/requests` | 待确认请求列表（接收方轮询） |
| 🤝 POST | `/api/upload/confirm` | 接收方接受 / 拒绝 |
| 📋 GET | `/api/clipboard` | 读取剪贴板文本（轮询） |
| 📨 POST | `/api/clipboard/send` | 发送文本（≤64KB） |
| ⬇️ GET | `/download/{filename}` | 下载（支持 Range） |

## 📦 安装与分发

- **安装包（推荐）**：从 [Releases](https://github.com/Hagoromo-CN/file-shell-public/releases/latest)
  下载 `FileShell_1.0.0_x64-setup.exe`——双击安装，中英文语言选择，
  自动静默下载 WebView2 运行时，数据落 `%APPDATA%\FileShell`，卸载不丢数据。
  秒装，无需网络
- **源码编译安装器**（备选）：`app/src-tauri/installer/一键安装.bat`——
  双击自动安装 Rust 工具链 + 编译 + 安装。适合需要自定义编译的场景
  （需联网下载 Rust 工具链 ~150MB，首次约 10-15 分钟）
- **免安装版**：直接拷贝 `server/target/release/file-shell.exe`（命令行版）
  或 `app/src-tauri/target/release/file-shell-app.exe`（窗口版）
- **命令行版**：`start.bat` / `start.sh`（首跑自动编译后端）

## 🚀 快速开始

```bash
git clone <repo> && cd file-shell
cd server && cargo build --release     # 首次约 10 分钟

./start.bat                            # Windows；macOS/Linux: bash start.sh
```

启动后终端打印本机访问地址与 PIN；两台设备连接同一热点，在另一台设备
的浏览器打开地址并输入 PIN。

> **接收模式仅支持浏览器直接打开 `http://<IP>:<external端口>`（同源访问）**。
> Tauri 桌面端不再提供跨源连接入口（浏览器预检会挡跨源请求）；跨源不承诺支持。

## 🚦 发布门禁（v0.22.1 起强制）

**CI 未绿不得打 tag / 发 release**（v0.22.0 曾只带源码、main CI 红）。

```bash
# 1) CI：GitHub Actions（main 分支）全部 job 绿 —— e2e-browser / build-and-test /
#    package 三平台 / tag-version / audit
# 2) 本地发布门禁（在目标 release commit 上）：
bash scripts/release-check.sh
#    覆盖：语法/契约/隔离/守卫/ledger/守卫×4 + fmt/clippy/test + tsc/build
#    + tag 一致性（tag 名 = 该 commit 版本，tag 必须打在当前 commit）
#    + 安装包产物存在性（CI package job 产出；本地 release 构建验证）
# 3) 发版：
git tag -a v0.22.1 -m "v0.22.1" && git push origin v0.22.1
# 4) Release 附件必须含安装包（NSIS msi / deb / dmg / APK）——
#    CI package job 的 upload-artifact 带 if-no-files-found: error，出包失败即红
```

## 🔧 开发

```bash
cd server
cargo build            # debug 构建
cargo test             # 单元测试（文件名安全等）
cargo build --release  # 发布构建（2.4MB，单一二进制）

# 本地 pre-push 门禁（一次性启用：git config core.hooksPath .githooks）
# 之后每次 push 前自动跑：脚本语法 + 前端契约 + 测试隔离守卫
git config core.hooksPath .githooks

# Tauri 桌面壳（单进程：后端 + 窗口）
cd app/src-tauri && cargo run

# 打包安装器（首次要 release 编译，约 10 分钟）
cd app/src-tauri && npx tauri build

cargo test              # 单元测试（文件名安全等）

```

## 📁 项目结构

```
server/                Rust 后端（库 + CLI 双目标）
  Cargo.toml           依赖（axum / tokio / serde / sha2 / hostname…）
  src/
    lib.rs             库入口：file_shell::run()（Tauri 壳与移动端链入点）
    main.rs           CLI 入口
    api.rs            页面 / 接口 / 单文件上传 / 下载（Range）
    chunked.rs        分片三接口 + confirm 门禁 + 流式文件读取
    confirm.rs        接收方确认机制 + 暂存区 + SHA-256 复验
    clipboard.rs      剪贴板文本互传
    netinfo.rs        本机可访问 IP 探测（UDP 探针 + 主机名反查）
    filenames.rs      文件名安全清理 + 结构化落地（land_path，含单元测试）
  static/              前端构建产物（Vite 输出，Rust include_dir! 内嵌）

app/                   Tauri 桌面壳
  src-tauri/
    Cargo.toml         依赖（tauri + file-shell 路径依赖）
    tauri.conf.json    打包配置（NSIS + WebView2 引导）
    src/main.rs       单进程：后端 tokio 任务 + WebView 窗口

app/web/               React 前端（Vite + TypeScript + Tailwind CSS）
  src/
    App.tsx           主组件
    lib/api.ts        API 封装（类型安全）
    lib/i18n.ts       中英文翻译
    components/       Button / Input / Toast / SpeedGauge
  vite.config.ts      构建输出到 server/static

downloads/            接收文件目录（运行时可配置，默认项目内）
```

## 🗺️ 路线图

- [x] MVP：上传 / 下载 / 进度 / 多文件 / 拖拽 / 地址探测
- [x] 断点续传（分片通道）
- [x] 传输完成通知
- [x] 接收方确认机制
- [x] Tauri 桌面壳集成
- [x] PIN 配对门禁
- [x] SHA-256 传输完整性校验（增量 + Web Worker）
- [x] 剪贴板文本互传
- [x] NSIS 安装包（即装即用）
- [ ] HTTPS 自签证书（可选延期：解锁非安全上下文的浏览器 API）
- [ ] Capacitor 移动端打包（Android / iOS 服务器端场景）

## ⚠️ 已知限制

- 传输为明文 HTTP，PIN 与文件内容可被同网段嗅探；仅在可信局域网使用
- 路由切分：localhost 暴露全部接口（WebView 用）；external 端口仅暴露发送侧接口（/api/info、/api/upload/*；/download/* 仅 local 端口），数据端点需 PIN 门禁
- 剪贴板同步内容在本机保留不超过 24 小时（超时自动清除）
- 公共 Wi-Fi 的 AP 隔离会阻断互传，需使用自建热点
- iOS Safari 大文件下载可靠性有限，建议 iOS 设备作为发送端
- 本项目尚未进行真机跨设备实测（开发中）

## 📄 许可证

MIT

---

# English

> The Chinese version is above. / 上方为中文版。

🔒 **Zero-install file & text sharing between any two devices on your own hotspot.**

Device A runs File Shell (installer or portable binary). Device B just opens
a browser — no app, no account, no cloud. Everything stays on your LAN. 🌐

Supported: **Windows · macOS · Linux** (desktop) · **Android · iOS** (browser receiver)

## 🎯 Design Goals

| Goal | How |
|---|---|
| 📱 Zero-install receiver | Pure web frontend — any modern browser |
| 🔒 No external dependencies | Hotspot LAN only, never touches the internet |
| 📦 Reliable large-file transfer | Chunked channel + resume + integrity checks |
| 🛡️ Controlled access | PIN gate + receiver confirmation |
| 💻 Cross-platform distribution | Single Rust binary + NSIS installer |

## ✨ Features

- 🔐 **PIN gate** — every data endpoint requires a 6-digit PIN (`x-pin` header); the server PIN persists across restarts so you can share it verbally
- ♻️ **Resumable uploads** — files ≥8MB go through a 2MB chunk channel; chunks land independently, progress is queryable, refreshes/reconnects skip what's arrived; failed chunks retry automatically
- ✅ **Receiver confirmation** — senders register a manifest first; data sits in staging until the receiver accepts it — strangers can't dump files into your folder
- 🔏 **SHA-256 integrity** — sender computes a streaming hash, server re-verifies on confirm; corrupted files are rejected and reported
- 📂 **Folder transfer** — pick a whole directory, structure preserved on the other side
- 📋 **Clipboard text** — send text (≤64KB), receiver polls and gets a card
- 🎚️ **Range downloads** — 206 Partial Content for iOS Safari streaming
- 🔔 **Completion notifications** — in-app toast + system notification (auto-fallback) + title flashing in background
- 🌊 **Streaming I/O** — upload / download / stitch all chunked; a 4GB file uses ~1MB of memory
- 🏠 **100% local assets** — CSS / JS all local; works with zero internet (hotspot scenarios)
- 📝 **Structured logging** — HTTP requests (method / path / status / latency), errors, and debug logs to `.logs/`; set `FILE_SHELL_DEBUG=1` for verbose mode

## 🏛️ Architecture

```
        ┌──────────────────────┐          ┌──────────────────────┐
        │  Device A (server)   │          │  Device B (client)   │
        │                      │          │                      │
        │  Rust + axum         │  ◄─────► │  Browser 🌐          │
        │  - serves the page   │   HTTP   │  - type address to connect│
        │  - receives files     │          │  - upload files      │
        │  - sends files        │          │  - download files    │
        └──────────────────────┘          └──────────────────────┘
              Tauri shell (optional)         Nothing to install 🎉
```

| Layer | Choice | Why |
|---|---|---|
| 🦀 Backend | **Rust + axum + tokio** | One binary, embeddable in Tauri — desktop & mobile share the same code |
| 🌐 Frontend | **React 19 + Vite + Tailwind CSS** | Component-based UI, type-safe, build output embedded via Rust `include_dir!` |
| 🪟 Desktop shell | **Tauri 2** | System WebView (WebView2 / WKWebView / WebKitGTK) — no bundled Chromium |
| 💿 Installer | NSIS (Windows) | currentUser mode (no admin) + auto WebView2 bootstrapper |

## 🛡️ Security Model

| Mechanism | Details |
|---|---|
| 🔐 PIN gate | All data endpoints require `x-pin`; CSPRNG generation, constant-time compare, per-IP rate limiting (5 fails → 60s lock). Only `/api/info`, `/api/pin`, `/api/hotspot`, `/api/logs` stay open |
| 🔀 Router split | localhost HTTP exposes all endpoints (WebView); external port exposes only unauthenticated endpoints — data endpoints not on external |
| 🔒 Download token | `/api/download-token` requires PIN; token bound to filename, CSPRNG, 5-min expiry, one-time use |
| ✅ Receiver confirmation | Unregistered uploads → 400; commit before confirmation → 403 |
| 🚫 Path-traversal safe | `safe_name()` strips dirs / filters chars / Windows reserved names / NFC normalize; `resolve_inside()` second lexical check |
| 🔏 Integrity | SHA-256 computed by sender, re-verified server-side; corrupted files rejected |
| 🆔 Session whitelist | Chunk & request IDs limited to hex + hyphens — no traversal via IDs |

## 🌐 HTTP API

All endpoints except `/api/info` & `/api/pin` require the `x-pin` header.

| Method | Path | Description |
|---|---|---|
| 📄 GET | `/` | Frontend page |
| 🎨 GET | `/static/{path}` | Static assets (css / js) |
| ℹ️ GET | `/api/info` | Host info (name / port / URLs / download dir) |
| 🔑 GET | `/api/pin` | Current PIN (onboarding) |
| 📋 GET | `/api/files` | Received files list (newest first) |
| 📤 POST | `/api/upload` | Single upload (staged until confirmed) |
| 🧩 POST | `/api/upload/chunk` | Chunk upload (request / session / filename / path / size / index / total + chunk) |
| 🔍 GET | `/api/upload/status?session=` | Chunk progress (resume basis) |
| ✅ POST | `/api/upload/commit` | Stitch when all chunks arrive (requires receiver confirmation) |
| 📝 POST | `/api/upload/request` | Register manifest (name / size / SHA-256 / relative path) |
| 👀 GET | `/api/upload/requests` | Pending confirmations (receiver polls) |
| 🤝 POST | `/api/upload/confirm` | Receiver accepts / rejects |
| 📋 GET | `/api/clipboard` | Read clipboard text (polling) |
| 📨 POST | `/api/clipboard/send` | Send text (≤64KB) |
| ⬇️ GET | `/download/{filename}` | Download (Range supported) |

## 📦 Installation & Distribution

- **🧑‍💻 Installer (recommended)** — Download `FileShell_1.0.0_x64-setup.exe`
  from [Releases](https://github.com/Hagoromo-CN/file-shell-public/releases/latest):
  double-click, language selector (中文/English), WebView2 runtime auto-installed silently,
  data lands in `%APPDATA%\FileShell` (survives uninstall). No network needed at install time.
- **🚀 Portable** — copy `server/target/release/file-shell.exe` (CLI) or
  `app/src-tauri/target/release/file-shell-app.exe` (windowed). Done.
- **⌨️ CLI** — `start.bat` (Windows) / `start.sh` (macOS / Linux);
  compiles the backend on first run.

## 🚀 Quick Start

```bash
git clone <repo> && cd file-shell
cd server && cargo build --release     # ~10 min first time

./start.bat                            # Windows; macOS/Linux: bash start.sh
```

The terminal prints your access URLs and PIN. Connect both devices to the
same hotspot, open the URL on the other device, enter the PIN. 🎉

## 🔧 Development

```bash
cd server
cargo build            # debug build
cargo test             # unit tests (filename safety, etc.)
cargo build --release  # release build

cd app/src-tauri
cargo run              # Tauri shell (single process: backend + window)
npx tauri build        # build installer
```

## 📁 Project Structure

```
server/                Rust backend (lib + CLI dual targets)
  src/
    lib.rs             Library entry: file_shell::run() (Tauri/mobile entry)
    main.rs           CLI entry
    api.rs            Pages / endpoints / single upload / download (Range)
    chunked.rs        Chunk endpoints + confirm gate + streaming readers
    confirm.rs        Receiver confirmation + staging + SHA-256 re-verify
    clipboard.rs      Clipboard text transfer
    netinfo.rs        Local IP detection (UDP probe + hostname lookup)
    filenames.rs      Filename safety + structured landing (land_path)
  static/             Frontend build output (Vite, embedded via Rust include_dir!)

app/                  Tauri desktop shell
  src-tauri/
    tauri.conf.json   Bundle config (NSIS + WebView2 bootstrapper)

app/web/              React frontend (Vite + TypeScript + Tailwind CSS)
  src/
    App.tsx           Main component
    lib/api.ts        API layer (type-safe)
    lib/i18n.ts       Chinese/English translations
    components/       Button / Input / Toast / SpeedGauge
  vite.config.ts      Build output to server/static
```

## 🗺️ Roadmap

- [x] MVP: upload / download / progress / multi-file / drag / address detection
- [x] Resumable chunked uploads
- [x] Completion notifications
- [x] Receiver confirmation
- [x] Tauri desktop shell
- [x] PIN gate
- [x] SHA-256 integrity
- [x] Folder transfer
- [x] Clipboard text
- [x] NSIS installer (ready-to-install)
- [ ] HTTPS self-signed cert (optional: unlocks secure-context browser APIs)
- [ ] Capacitor mobile packaging (Android / iOS server scenarios)

## ⚠️ Known Limitations

- Traffic is plaintext HTTP (sniffable on LAN); PIN gates access & operations — HTTPS is an open evaluation item
- Public Wi-Fi AP isolation blocks device-to-device traffic — use a self-hosted hotspot
- iOS Safari large downloads are flaky; prefer iOS as the *sender*
- Real-device cross-device testing is pending (in development)

## 📄 License

MIT
