# File Shell

**热点 / 局域网跨设备文件互传工具** · `v0.12.0`（开发中）

设备 A 开启热点充当服务器，设备 B 只要有浏览器就能收发文件——**接收端零安装**。
覆盖 Windows / macOS / Linux / Android / iOS。

```
        ┌──────────────────────┐          ┌──────────────────────┐
        │   设备 A（服务器端）  │          │   设备 B（客户端）    │
        │                      │          │                      │
        │  Rust + axum         │  ◄─────► │  浏览器               │
        │  - 提供网页           │   HTTP   │  - 扫码 / 输地址打开   │
        │  - 收文件（分片续传） │          │  - 选文件上传          │
        │  - 发文件（Range）    │          │  - 点击下载            │
        └──────────────────────┘          └──────────────────────┘
```

---

## 特性

- **零安装接收**：任何现代浏览器即可访问，无需原生 App
- **PIN 门禁**：数据接口全部要 6 位 PIN（x-pin 头），陌生人连上也什么都做不了
- **二维码直连**：手写纯 JS 编码器（字节模式 / 纠错 L / 版本 1–10），扫码免手输 IP；点击地址行可切换二维码内容
- **断点续传**：大文件（≥8MB）走 2MB 分片通道，分片独立落盘、状态可查、页面刷新/断线重连后自动续传；单片失败自动重试
- **接收方确认**：发送前先报备，接收方横幅"接受/拒绝"确认后才落盘——同网段陌生人不能塞文件
- **SHA-256 完整性校验**：发送方流式算哈希，服务端确认时复验，坏文件拒收丢弃
- **文件夹整体传输**：webkitdirectory 选目录，服务端按原目录结构落地
- **剪贴板文本互传**：POST 文本 + 轮询回读，64KB 上限
- **传输完成通知**：应用内 toast + 系统通知（非安全上下文自动降级）+ 页面后台标题闪烁
- **下载侧 Range**：206 Partial Content，iOS Safari 分段下载必需
- **流式 IO**：上传/下载/拼接全程分块读写，4GB 文件内存占用仅 1MB 缓冲
- **本地资源**：CSS/JS/二维码/哈希全部本地生成，热点无外网场景可用
- **跨平台后端**：Rust + axum，单一二进制，Windows/macOS/Linux 通用，且可直接嵌入 Tauri（桌面/移动端复用同一套代码）

## 技术栈

| 层 | 选型 | 说明 |
|---|---|---|
| 后端 | **Rust + axum + tokio** | 2026-12-05 由 Python/FastAPI 重写；为 Tauri 桌面壳与移动端集成扫清技术债（Python 无移动端运行时） |
| 前端 | 原生 JS（零依赖） | XHR 上传进度、canvas 二维码、localStorage 续传会话 |
| 桌面壳 | **Tauri（已集成）**：`app/` 链 file-shell 库单进程运行，系统 WebView |

## 快速开始

环境要求：**Rust 工具链**（[rustup.rs](https://rustup.rs)）——这是唯一的前置条件。

```bash
git clone <repo> && cd file-shell
cd server && cargo build --release     # 首次约 10 分钟

# Windows
./start.bat                            # 或直接运行 server/target/release/file-shell.exe
# macOS / Linux
bash start.sh                          # 或 server/target/release/file-shell
```

启动后终端打印本机访问地址，两台设备连同一热点后在**另一台设备**的浏览器打开即可：

```
  在【另一台设备】的浏览器里打开下面任一地址：
    1. http://192.168.137.1:8765 ← 优先试这个
```

**Windows 首次运行需在防火墙弹窗勾选"专用/公用"放行**（见下文排查）。

## HTTP API

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/` | 前端页面 |
| GET | `/static/{path}` | 静态资源（css/js） |
| GET | `/api/info` | 本机信息（主机名/端口/可访问地址/存放目录） |
| GET | `/api/files` | 已收到文件列表（时间倒序） |
| POST | `/api/upload` | 单文件上传（先报备，进暂存区，确认后落盘） |
| POST | `/api/upload/chunk` | 分片上传（request + session/filename/size/index/total + chunk） |
| GET | `/api/upload/status?session=` | 查询已收分片（断点续传依据） |
| POST | `/api/upload/commit` | 全片到齐后校验拼接（**需接收方已确认**） |
| POST | `/api/upload/request` | 报备文件清单（文件名/大小，不传数据） |
| GET | `/api/upload/requests` | 待确认请求列表（接收方页面轮询） |
| POST | `/api/upload/confirm` | 接收方接受 / 拒绝 |
| GET | `/api/clipboard` | 读剪贴板文本（轮询） |
| POST | `/api/clipboard/send` | 发送文本（≤64KB） |
| GET | `/download/{filename}` | 下载（支持 Range） |

> 数据接口均需 `x-pin` 请求头（6 位 PIN，见 `/api/pin`）。

## 安全设计

| 位置 | 防护 |
|---|---|
| `safe_name()` | 路径穿越：剥目录段 / 过滤非法字符 / Windows 保留名 / NFC 归一化（修 iOS·Mac 中文乱码）/ 120 字符截断 |
| `resolve_inside()` | 第二层：词法归一化后验证目标路径仍在 downloads 内 |
| `unique_path()` | 重名自动加 `(1)(2)`，不覆盖 |
| 会话白名单 | 分片 session 仅允许十六进制+连字符，堵路径穿越 |
| 流式写入 | 上传按 1MB 分块落盘，杜绝大文件内存耗尽 |
| **confirm 机制** | 接收方确认门禁：无报备上传直接 400，commit 前未确认 403——陌生人不能往 downloads 塞文件 |
| 无 CDN | 全部资源本地生成，热点无外网可用 |

## 项目结构

```
server/            Rust 后端（库 + CLI 双目标）
  Cargo.toml       依赖（axum/tokio/serde/unicode-normalization…）
  src/
    lib.rs         库入口：file_shell::run()（Tauri 壳/移动端链进来用）
    main.rs        CLI 薄壳：读端口 → run()
    api.rs         页面/接口/单文件上传/下载（Range）
    chunked.rs     分片三接口 + confirm 门禁 + 流式文件读取（spawn_blocking）
    confirm.rs     接收方确认机制：报备/查询/确认 + 暂存区 + TTL 清理 + SHA-256 复验
    clipboard.rs   剪贴板文本互传（send/get）
    netinfo.rs     本机可访问 IP 探测（UDP 探针 + 主机名反查）
    filenames.rs   文件名安全清理 + 文件夹结构化落地（land_path，含 7 个单元测试）
  static/          前端：index.html / app.css / app.js / qrcode.js / sha256.js

app/               Tauri 桌面壳（主壳，单进程链 file-shell 库）
  src-tauri/
    Cargo.toml     依赖（tauri + file-shell 路径依赖）
    tauri.conf.json 配置（frontendDist 指向 server/static）
    src/main.rs    后端 tokio 任务 + WebView 窗口（随机端口）

desktop/          Electron 桌面壳（备用；本机渲染层卡死，日常用 Tauri 壳）
tools/
  selftest.py     九项自测（纯标准库，测任何后端通用）
  qr_verify.py    二维码四层交叉验证
downloads/        收到的文件（运行时生成，不入库）
```

## 分发（即装即用）

- **安装包**（推荐）：`npx tauri build` 后生成 NSIS 安装器
  `app/src-tauri/target/release/bundle/nsis/FileShell_0.12.0_x64-setup.exe`——
  双击安装，中英文语言选择，自动静默下载 WebView2 运行时，
  数据落 `%APPDATA%\FileShell`（卸载不丢数据）
- **免安装版**：直接拷贝 `server/target/release/file-shell.exe`（命令行版）
  或 `app/src-tauri/target/release/file-shell-app.exe`（窗口版）
- **命令行版**：`start.bat` / `start.sh`（首跑自动编译后端）

## 开发

```bash
cd server
cargo build            # debug 构建
cargo test             # 单元测试（文件名安全等）
cargo build --release  # 发布构建（2.4MB，单一二进制）

# Tauri 桌面壳（单进程：后端 + 窗口）
cd app/src-tauri && cargo run

# 打包安装器（首次要 release 编译，约 10 分钟）
cd app/src-tauri && npx tauri build

python tools/selftest.py          # 对运行中的服务跑十二项自测
python tools/selftest.py 49045     # 指定端口
```

二维码编码器经四层交叉验证（结构检查 → Reed-Solomon syndrome → 文本回读 → 与 `qrcode` 参考库逐模块比对），12/12 用例一致。

## 路线图

- [x] MVP：上传/下载/进度/多文件/拖拽/地址探测
- [x] 二维码扫码直连
- [x] 上传侧分片断点续传
- [x] 传输完成系统通知
- [x] 接收方"确认接收"机制
- [x] Tauri 桌面壳集成（单进程链 file-shell 库，移动端可复用）
- [x] PIN 配对门禁
- [x] SHA-256 传输完整性校验
- [x] 文件夹整体传输
- [x] 剪贴板文本互传
- [ ] HTTPS 自签证书（可选：代价是证书警告 + 维护成本，收益是解锁非安全上下文 API）

## 已知限制

- `http://` 明文传输（自签证书对小白更麻烦），PIN 门禁已挡住数据接口，但接入仍开放——HTTPS 为可选延期项
- 公共 Wi-Fi 的 AP 隔离会阻断互传，需改用自建热点
- iOS Safari 大文件下载不可靠（建议 iPhone 当发送方）
- 尚未做真机跨设备实测（开发中）

## 许可证

MIT
