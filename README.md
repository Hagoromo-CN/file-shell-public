# File Shell

**局域网跨设备文件互传工具** · `v1.0.0` (preview)

File Shell 通过自建热点组建微型局域网，使任意两台设备之间实现零安装的
文件与文本互传。发送端运行本工具（或使用安装包），接收端仅需任意现代
浏览器——无需安装、无需账号、不经过任何外部服务器，全部数据仅在本机
与对端设备之间流动。

支持平台：Windows / macOS / Linux（桌面端）、Android / iOS（浏览器接收端）。

---

## 设计目标

| 目标 | 实现方式 |
|---|---|
| 接收端零安装 | 纯网页前端，任何现代浏览器可用 |
| 无外部依赖 | 热点直连局域网，数据不经过公网服务器 |
| 大文件可靠传输 | 分片通道 + 断点续传 + 完整性校验 |
| 受控访问 | PIN 门禁 + 接收方确认机制 |
| 跨平台分发 | Rust 单二进制 + NSIS 安装包（Windows） |

## 功能特性

- **PIN 门禁**：全部数据接口要求 6 位 PIN（`x-pin` 请求头），接入控制
  与操作权限分离；服务端 PIN 持久化，重启不变，便于当面分享
- **二维码直连**：手写纯 JS 编码器（字节模式 / 纠错级别 L / 版本 1–10），
  扫码即达，无需手输 IP
- **断点续传**：大文件（≥8MB）走 2MB 分片通道；分片独立落盘、状态可查，
  页面刷新或断线重连后自动跳过已收分片；单片失败自动重试
- **接收方确认**：发送前报备清单，数据进入暂存区；接收方确认接受后
  文件方可落盘——同网段未授权者无法向本机投放文件
- **SHA-256 完整性校验**：发送方流式计算哈希，服务端确认时复验，
  损坏文件拒收并回报清单
- **文件夹整体传输**：保留原目录结构落地
- **剪贴板文本互传**：文本直传（≤64KB），轮询回读
- **下载侧 Range 支持**：206 Partial Content，满足 iOS Safari 分段下载
- **传输完成通知**：应用内提示 + 系统通知（非安全上下文自动降级）+
  后台标题闪烁
- **流式 I/O**：上传、下载、拼接全程分块处理，4GB 文件内存占用恒定
- **纯本地资源**：CSS / JS / 二维码 / 哈希全部本地生成，无 CDN 依赖，
  热点无外网场景可用

## 架构

```
        ┌──────────────────────┐          ┌──────────────────────┐
        │   设备 A（服务器端）  │          │   设备 B（客户端）    │
        │                      │          │                      │
        │  Rust + axum         │  ◄─────► │  浏览器               │
        │  - 提供网页           │   HTTP   │  - 扫码或输入地址      │
        │  - 接收文件           │          │  - 上传文件           │
        │  - 发送文件           │          │  - 下载文件           │
        └──────────────────────┘          └──────────────────────┘
              Tauri 桌面壳（可选）             无需安装任何软件
```

| 层 | 选型 | 说明 |
|---|---|---|
| 后端 | **Rust + axum + tokio** | 单一二进制，可直接嵌入 Tauri，桌面与移动端复用同一套代码 |
| 前端 | 原生 JavaScript（零依赖） | XHR 上传进度、canvas 二维码、流式哈希、localStorage 续传会话 |
| 桌面壳 | **Tauri 2** | 系统 WebView（WebView2 / WKWebView / WebKitGTK），替代自带 Chromium 的 Electron |
| 安装器 | NSIS（Windows） | currentUser 模式免管理员，自动引导 WebView2 运行时 |

## 安全模型

| 机制 | 说明 |
|---|---|
| PIN 门禁 | 除 `/api/info`、`/api/pin` 引导接口外，全部数据接口要求 `x-pin` 头；缺失或错误返回 403 |
| 接收方确认 | 无报备的上传直接 400；commit 前校验确认状态，未确认返回 403 |
| 路径穿越防护 | `safe_name()` 剥离目录段 / 过滤非法字符 / Windows 保留名 / NFC 归一化；`resolve_inside()` 第二层词法校验 |
| 完整性校验 | SHA-256 发送方计算、服务端复验，损坏文件拒收丢弃 |
| 会话标识白名单 | 分片与报备标识仅允许十六进制与连字符，堵路径穿越 |

## HTTP API

除 `/api/info`、`/api/pin` 外，均需 `x-pin` 请求头。

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/` | 前端页面 |
| GET | `/static/{path}` | 静态资源（css / js） |
| GET | `/api/info` | 本机信息（主机名 / 端口 / 可访问地址 / 存放目录） |
| GET | `/api/pin` | 当前 PIN（引导用） |
| GET | `/api/files` | 已接收文件列表（时间倒序） |
| POST | `/api/upload` | 单文件上传（先报备，进暂存区，确认后落盘） |
| POST | `/api/upload/chunk` | 分片上传（request / session / filename / path / size / index / total + chunk） |
| GET | `/api/upload/status?session=` | 分片进度查询（断点续传依据） |
| POST | `/api/upload/commit` | 全片到齐后校验拼接（要求接收方已确认） |
| POST | `/api/upload/request` | 报备文件清单（名称 / 大小 / SHA-256 / 相对路径） |
| GET | `/api/upload/requests` | 待确认请求列表（接收方轮询） |
| POST | `/api/upload/confirm` | 接收方接受 / 拒绝 |
| GET | `/api/clipboard` | 读取剪贴板文本（轮询） |
| POST | `/api/clipboard/send` | 发送文本（≤64KB） |
| GET | `/download/{filename}` | 下载（支持 Range） |

## 安装与分发

**安装包（推荐）**：`npx tauri build` 生成 NSIS 安装器
`app/src-tauri/target/release/bundle/nsis/FileShell_1.0.0_x64-setup.exe`：
双击安装，中英文语言选择，自动静默下载 WebView2 运行时，
数据落 `%APPDATA%\FileShell`，卸载不丢数据。

**免安装版**：直接拷贝 `server/target/release/file-shell.exe`
（命令行版）或 `app/src-tauri/target/release/file-shell-app.exe`
（窗口版）。

**命令行版**：`start.bat`（Windows）/ `start.sh`（macOS / Linux），
首次运行自动编译后端。

## 快速开始

```bash
git clone <repo> && cd file-shell
cd server && cargo build --release     # 首次约 10 分钟

./start.bat                            # Windows；macOS/Linux: bash start.sh
```

启动后终端打印本机访问地址与 PIN；两台设备连接同一热点，在另一台设备
的浏览器打开地址并输入 PIN。

## 开发

```bash
cd server
cargo build            # debug 构建
cargo test             # 单元测试（文件名安全等）
cargo build --release  # 发布构建

cd app/src-tauri
cargo run              # Tauri 桌面壳（单进程：后端 + 窗口）
npx tauri build        # 打包安装器

python tools/selftest.py          # 十二项自测（纯标准库，测任何后端通用）
python tools/selftest.py 49045    # 指定端口
```

## 项目结构

```
server/                Rust 后端（库 + CLI 双目标）
  Cargo.toml           依赖（axum / tokio / serde / sha2 / hostname…）
  src/
    lib.rs             库入口：file_shell::run()（Tauri 壳与移动端链入点）
    main.rs            CLI 入口
    api.rs             页面 / 接口 / 单文件上传 / 下载（Range）
    chunked.rs         分片三接口 + confirm 门禁 + 流式文件读取
    confirm.rs         接收方确认机制 + 暂存区 + SHA-256 复验
    clipboard.rs       剪贴板文本互传
    netinfo.rs         本机可访问 IP 探测（UDP 探针 + 主机名反查）
    filenames.rs       文件名安全清理 + 结构化落地（land_path，含单元测试）
  static/              前端：index.html / app.css / app.js / qrcode.js / sha256.js

app/                   Tauri 桌面壳
  src-tauri/
    Cargo.toml         依赖（tauri + file-shell 路径依赖）
    tauri.conf.json    打包配置（NSIS + WebView2 引导）
    src/main.rs        单进程：后端 tokio 任务 + WebView 窗口

desktop/               Electron 桌面壳（备用；本机渲染层受限，日常用 Tauri 壳）
tools/
  selftest.py         十二项自测
  qr_verify.py        二维码四层交叉验证
downloads/            接收文件目录（运行时可配置，默认项目内）
```

## 路线图

- [x] MVP：上传 / 下载 / 进度 / 多文件 / 拖拽 / 地址探测
- [x] 二维码扫码直连
- [x] 断点续传（分片通道）
- [x] 传输完成通知
- [x] 接收方确认机制
- [x] Tauri 桌面壳集成
- [x] PIN 配对门禁
- [x] SHA-256 完整性校验
- [x] 文件夹整体传输
- [x] 剪贴板文本互传
- [x] NSIS 安装包（即装即用）
- [ ] HTTPS 自签证书（可选延期：解锁非安全上下文的浏览器 API）
- [ ] Capacitor 移动端打包（Android / iOS 服务器端场景）

## 已知限制

- 传输为明文 HTTP（局域网内可被嗅探）；PIN 门禁控制接入与操作，
  内容加密留待 HTTPS 评估
- 公共 Wi-Fi 的 AP 隔离会阻断互传，需使用自建热点
- iOS Safari 大文件下载可靠性有限，建议 iOS 设备作为发送端
- 本项目尚未进行真机跨设备实测（开发中）

## 许可证

MIT
