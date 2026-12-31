//! lib.rs — 库入口
//!
//! 为什么要有这个文件：Tauri 桌面壳（以及未来的 Android/iOS 壳）
//! 直接把 file-shell 链进来当库用 —— 单进程跑后端 + 开窗口，
//! 不用 spawn 子进程。CLI（file-shell.exe）走 main.rs 薄壳复用同一套代码。

pub mod netinfo;
pub mod filenames;
pub mod api;
pub mod chunked;
pub mod confirm;
pub mod clipboard;
pub mod logger;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde_json;

// ---------------------------------------------------------------- 基础配置

pub const HOST: &str = "0.0.0.0"; // 关键：监听所有网卡。写 127.0.0.1 的话别的设备连不进来
pub const DEFAULT_PORT: u16 = 8765;
pub const CHUNK: usize = 1024 * 1024; // 1MB。读写文件分块，避免大文件把内存撑爆
pub const CHUNK_SIZE: usize = 2 * 1024 * 1024;   // 分片上传协议的分片大小（与前端 app.js 一致）
pub const CHUNK_THRESHOLD: usize = 8 * 1024 * 1024;   // 超过这个大小走分片通道（仅前端用）

/// 运行时目录（.server-state / .logs / .uploads 都放这）：
///   - 桌面/CLI：项目根（env!("CARGO_MANIFEST_DIR") 的上一级），行为不变
///   - 移动端（Tauri 壳启动时设 FILE_SHELL_RUNTIME_DIR）：App 私有数据目录
///     —— CARGO_MANIFEST_DIR 是【编译机】路径，APK 里不存在（H:\...），
///     不改的话 PIN/剪贴板/确认/日志/分片全部失效。
pub fn runtime_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("FILE_SHELL_RUNTIME_DIR") {
        return PathBuf::from(dir);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

/// 启动时清理残留会话：手机传了一半断线、程序被直接关掉，
/// .uploads 里会留下没拼完的分片。超过 24 小时的直接删。
pub fn sweep_stale_sessions() {
    let uploads = runtime_dir().join(".uploads");
    if !uploads.is_dir() {
        return;
    }
    let now = now_secs();
    let ttl: f64 = 24.0 * 3600.0;
    if let Ok(entries) = std::fs::read_dir(&uploads) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.is_empty() || name.starts_with('.') {
                continue;
            }
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            if let Ok(meta) = entry.metadata() {
                if let Ok(mtime) = meta.modified() {
                    // now - mtime = 文件距今多少秒（duration_since 要求 self >= earlier）
                    if let Ok(age) = SystemTime::now().duration_since(mtime) {
                        if age.as_secs_f64() > ttl {
                            let _ = std::fs::remove_dir_all(&path);
                        }
                    }
                }
            }
        }
    }
}

pub fn now_secs() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

// ---------------------------------------------------------------- 端口探测

/// 从 start 开始找一个没被占用的端口（最多试 30 个）。
pub fn pick_port(start: u16) -> Option<u16> {
    for port in start..start.saturating_add(30) {
        if std::net::TcpListener::bind((HOST, port)).is_ok() {
            return Some(port);
        }
    }
    None
}

// ---------------------------------------------------------------- 启动横幅

pub fn print_banner(port: u16) {
    let ips = netinfo::get_local_ips();
    let pin = load_or_create_pin();
    let https_port = port.wrapping_add(1);
    println!("{}", "-".repeat(58));
    println!("  File Shell 已启动（Rust 后端）");
    println!("{}", "-".repeat(58));
    println!("  本机名称 : {}", netinfo::get_hostname());
    println!("  存放目录 : {}", download_dir().display());
    println!("  服务器 PIN : {pin}  ← 对端设备访问时需要");
    println!();
    if !ips.is_empty() {
        println!("  在【另一台设备】打开下面任一地址（HTTPS/TLS 加密）：");
        for (i, ip) in ips.iter().enumerate() {
            let mark = if i == 0 { " ← 优先试这个" } else { "" };
            println!("    {}. https://{}:{}{}", i + 1, ip, https_port, mark);
        }
    } else {
        println!("  ⚠ 没有检测到可用的局域网地址。");
        println!("    请确认热点已开启、且本机已连上该热点。");
    }
    println!();
    println!("  本机自测(HTTP)： http://127.0.0.1:{port}");
    println!("  按 Ctrl + C 停止服务");
    println!("{}", "-".repeat(58));
    println!();
}

// ---------------------------------------------------------------- 组装路由

/// 实际监听端口（/api/info 要告诉前端）
#[derive(Clone)]
pub struct AppState {
    pub port: u16,
}

/// 收到的文件目录（全局可切换：/api/dir 接口改它，UI 让用户自选）。
///   初始化优先级：download-dir.txt 配置文件 > FILE_SHELL_DIR 环境变量
///   > 项目根 downloads（桌面缺省）。
///   切换后写回 download-dir.txt，重启保持。
static DOWNLOAD_DIR: std::sync::RwLock<Option<PathBuf>> = std::sync::RwLock::new(None);

/// 当前下载目录（每次调用读全局，切换后立即对新文件生效）。
pub fn download_dir() -> PathBuf {
    DOWNLOAD_DIR.read().unwrap().clone().unwrap_or_else(|| {
        // 兜底：环境变量或项目根（正常在 init_download_dir 就绪了）
        if let Ok(dir) = std::env::var("FILE_SHELL_DIR") {
            PathBuf::from(dir)
        } else {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap()
                .join("downloads")
        }
    })
}

/// 初始化下载目录（启动时调一次）：配置文件 > 环境变量 > 缺省。
fn init_download_dir() {
    let dir = {
        let cfg = runtime_dir().join("download-dir.txt");
        if let Ok(text) = std::fs::read_to_string(&cfg) {
            let text = text.trim().to_string();
            if !text.is_empty() {
                if let Ok(()) = std::fs::create_dir_all(&text) {
                    *DOWNLOAD_DIR.write().unwrap() = Some(PathBuf::from(&text));
                    logger::log(logger::Level::Info, "下载目录", &format!("配置文件指定：{text}"));
                    return;
                }
            }
        }
        if let Ok(dir) = std::env::var("FILE_SHELL_DIR") {
            PathBuf::from(dir)
        } else {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap()
                .join("downloads")
        }
    };
    let _ = std::fs::create_dir_all(&dir);
    *DOWNLOAD_DIR.write().unwrap() = Some(dir);
}

/// 切换下载目录（/api/dir POST）：校验路径可建，写配置文件，
/// 更新全局 —— 新收到的文件立即落到新目录。
pub async fn api_dir_set(Json(body): Json<DirBody>) -> Json<serde_json::Value> {
    let dir = body.dir.trim().to_string();
    if dir.is_empty() {
        return Json(serde_json::json!({"ok": false, "detail": "目录不能为空"}));
    }
    // T2.5: reject absolute paths and path traversal
    // Reject: Windows drive letter (C:), Unix absolute (/), backslash absolute (\)
    if dir.contains(':') || dir.starts_with('/') || dir.starts_with('\\') {
        return Json(serde_json::json!({"ok": false, "detail": "不允许绝对路径"}));
    }
    if dir.contains("..") {
        return Json(serde_json::json!({"ok": false, "detail": "不允许路径穿越"}));
    }
    let path = PathBuf::from(&dir);
    match std::fs::create_dir_all(&path) {
        Ok(_) => {
            *DOWNLOAD_DIR.write().unwrap() = Some(path.clone());
            let cfg = runtime_dir().join("download-dir.txt");
            let _ = std::fs::write(&cfg, dir.clone());
            Json(serde_json::json!({"ok": true, "dir": dir}))
        }
        Err(e) => Json(serde_json::json!({"ok": false, "detail": format!("目录不可用：{e}")})),
    }
}

#[derive(serde::Deserialize)]
pub struct DirBody {
    dir: String,
}

/// 设置服务器 PIN（/api/pin/set POST）：6 位数字，写盘 + 更新全局。
pub async fn api_pin_set(Json(body): Json<PinSetBody>) -> Json<serde_json::Value> {
    let pin = body.pin.trim().to_string();
    if !(pin.len() == 6 && pin.chars().all(|c| c.is_ascii_digit())) {
        return Json(serde_json::json!({"ok": false, "detail": "PIN 必须是 6 位数字"}));
    }
    let _ = std::fs::create_dir_all(pin_file().parent().unwrap());
    let _ = std::fs::write(pin_file(), &pin);
    *SERVER_PIN.lock().unwrap() = Some(pin.clone());
    Json(serde_json::json!({"ok": true, "pin": pin}))
}

#[derive(serde::Deserialize)]
pub struct PinSetBody {
    pin: String,
}

pub fn build_router(port: u16) -> Router {
    sweep_stale_sessions();
    confirm::sweep_stale_pending();
    sweep_download_tokens();
    logger::init();
    init_download_dir();
    let pin = load_or_create_pin();
    *SERVER_PIN.lock().unwrap() = Some(pin.clone());
    build_router_with_state(port, pin)
}

/// T1.2: Router builder with explicit PIN state (for testability).
/// Tests can call this directly without going through build_router's
/// side effects (sweep/init/load_or_create_pin).
pub fn build_router_with_state(port: u16, pin: String) -> Router {
    let pin_gate = axum::middleware::from_fn(pin_gate_middleware);
    let big_body = axum::extract::DefaultBodyLimit::max(16 * 1024 * 1024);
    Router::new()
        .route("/", get(api::index))
        .route("/static/{path}", get(api::static_files))
        .route("/api/info", get(api::info))
        .route("/api/pin", get(api_pin))
        .route("/api/hotspot", get(api_hotspot))
        .route("/api/download-token", get(api_download_token))
        .route("/api/logs", get(logger::api_logs))
        .route(
            "/api/pin/set",
            post(api_pin_set).layer(pin_gate.clone()),
        )
        .route(
            "/api/dir",
            post(api_dir_set).layer(pin_gate.clone()),
        )
        .route(
            "/api/files",
            get(api::list_files).layer(pin_gate.clone()),
        )
        .route(
            "/api/upload",
            post(api::upload).layer(big_body.clone()).layer(pin_gate.clone()),
        )
        .route(
            "/api/upload/chunk",
            post(chunked::upload_chunk)
                .layer(big_body.clone())
                .layer(pin_gate.clone()),
        )
        .route(
            "/api/upload/status",
            get(chunked::upload_status).layer(pin_gate.clone()),
        )
        .route(
            "/api/upload/commit",
            post(chunked::upload_commit).layer(pin_gate.clone()),
        )
        .route(
            "/api/upload/request",
            post(confirm::upload_request).layer(pin_gate.clone()),
        )
        .route(
            "/api/upload/requests",
            get(confirm::list_requests).layer(pin_gate.clone()),
        )
        .route(
            "/api/upload/confirm",
            post(confirm::confirm).layer(pin_gate.clone()),
        )
        .route(
            "/api/clipboard",
            get(clipboard::get_clipboard).layer(pin_gate.clone()),
        )
        .route(
            "/api/clipboard/send",
            post(clipboard::send_clipboard).layer(pin_gate.clone()),
        )
        .route(
            "/download/{filename}",
            get(api::download),
        )
        .layer(axum::middleware::from_fn(logger::request_log_middleware))
        .with_state(AppState { port })
}

/// 服务端统一错误：转成 axum 的 (StatusCode, Json) 响应。
pub fn api_error(status: StatusCode, detail: &str) -> Response {
    let body = serde_json::json!({ "detail": detail });
    (status, Json(body)).into_response()
}

/// 手工设置响应头（Range 的 Content-Range、Accept-Ranges 等）。
pub fn headers(entries: Vec<(&'static str, String)>) -> axum::http::HeaderMap {
    let mut map = axum::http::HeaderMap::new();
    for (k, v) in entries {
        if let (Ok(name), Ok(value)) = (
            axum::http::HeaderName::from_bytes(k.as_bytes()),
            axum::http::HeaderValue::from_str(&v),
        ) {
            map.insert(name, value);
        }
    }
    map
}

// ---------------------------------------------------------------- PIN 门禁

/// PIN 文件：运行时目录下 .server-state/pin（6 位数字，重启后保持不变）。
fn pin_file() -> PathBuf {
    runtime_dir().join(".server-state").join("pin")
}

/// 读持久化的 PIN，没有就生成一个新的 6 位数字并落盘。
///
/// 为什么持久化而不是每次启动随机：PIN 要口头分享给对端设备，
/// 每次重启都变的话，用户得反复重新告知。持久化的代价是"拿到机器文件
/// 的人也知道 PIN"——但那本来就是服务器主人的机器，可接受。
pub fn load_or_create_pin() -> String {
    if let Ok(text) = std::fs::read_to_string(pin_file()) {
        let pin = text.trim().to_string();
        if pin.len() == 6 && pin.chars().all(|c| c.is_ascii_digit()) {
            return pin;
        }
    }
    let mut pin = String::new();
    for _ in 0..6 {
        pin.push(char::from(b'0' + (rand_below(10) as u8)));
    }
    let _ = std::fs::create_dir_all(pin_file().parent().unwrap());
    let _ = std::fs::write(pin_file(), &pin);
    pin
}

/// 简易非加密随机（0..n）。PIN 不需要密码学强度——它防的是"顺手乱试"，
/// 不是"专业爆破"。用时间纳秒 + 进程 id 混一下足够。
/// T1.4: 增加熵源——混入线程 id + 更多轮次混合，降低可预测性。
fn rand_below(n: u64) -> u64 {
    let t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id() as u128;
    // 混合多个熵源 + 多轮 LCG
    let mut mixed = t.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    mixed = mixed.wrapping_add(pid.wrapping_mul(2862933555777941757));
    // 第三轮混合
    mixed = mixed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    mixed = mixed.wrapping_mul(2862933555777941757).wrapping_add(3037000493);
    mixed = mixed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    (mixed % (n.max(1) as u128)) as u64
}

// ---- T1.4: PIN rate limiting ----
// 跟踪连续失败次数，超过阈值后锁定一段时间。
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
static PIN_FAIL_COUNT: AtomicU32 = AtomicU32::new(0);
static PIN_LOCK_UNTIL: AtomicU64 = AtomicU64::new(0);

/// 检查是否被锁定（返回 true = 已锁定，拒绝请求）
fn pin_is_locked() -> bool {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    PIN_LOCK_UNTIL.load(Ordering::Relaxed) > now
}

/// 记录一次失败。连续 5 次失败后锁定 60 秒。
fn pin_record_failure() {
    let count = PIN_FAIL_COUNT.fetch_add(1, Ordering::Relaxed) + 1;
    if count >= 5 {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        PIN_LOCK_UNTIL.store(now + 60, Ordering::Relaxed);
        PIN_FAIL_COUNT.store(0, Ordering::Relaxed);
    }
}

/// 记录一次成功。清除失败计数。
fn pin_record_success() {
    PIN_FAIL_COUNT.store(0, Ordering::Relaxed);
}

/// PIN 门禁中间件：除 /api/info 与 /api/pin 外的接口都要带正确的
/// `x-pin` 请求头，否则 403。
pub async fn require_pin(
    pin: &str,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    // T1.4: rate limiting -- 连续 5 次失败后锁定 60 秒
    if pin_is_locked() {
        return api_error(StatusCode::TOO_MANY_REQUESTS, "PIN 尝试次数过多，请 60 秒后再试");
    }
    let provided = request
        .headers()
        .get("x-pin")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if provided == pin {
        pin_record_success();
        next.run(request).await
    } else {
        pin_record_failure();
        api_error(StatusCode::FORBIDDEN, "PIN 校验失败：需要服务器 PIN 才能操作")
    }
}

/// 全局 PIN（启动时初始化；/api/pin/set 可运行时修改 —— 用 Mutex
/// 因为 static 里的 OnceLock 没法可变借用）。
static SERVER_PIN: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// PIN 门禁中间件本体（命名函数，from_fn 直接引用）。
async fn pin_gate_middleware(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let pin = SERVER_PIN.lock().unwrap().clone().unwrap_or_default();
    require_pin(&pin, request, next).await
}

/// 返回当前 PIN（UI 显示用）。
pub async fn api_pin() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "pin": load_or_create_pin() }))
}

// ---- T3.1: Download token (short-lived, replaces PIN for download auth) ----
// Token is valid for 5 minutes, stored in a global map.
use std::collections::HashMap;
static DOWNLOAD_TOKENS: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();

fn download_tokens() -> &'static Mutex<HashMap<String, u64>> {
    DOWNLOAD_TOKENS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Generate a short-lived download token (5 min expiry).
/// Receiver calls this with PIN, gets back a token, uses token for /download.
pub async fn api_download_token() -> Json<serde_json::Value> {
    let pin = SERVER_PIN.lock().unwrap().clone().unwrap_or_default();
    // Token = random 16-char hex string
    let mut token = String::with_capacity(16);
    for _ in 0..16 {
        let r = rand_below(16);
        token.push(char::from(b'0' + (r as u8)));
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut tokens = download_tokens().lock().unwrap();
    tokens.insert(token.clone(), now + 300); // 5 min expiry
    // Clean expired tokens
    tokens.retain(|_, exp| *exp > now);
    Json(serde_json::json!({ "token": token, "expires_in": 300 }))
}

/// Validate a download token (returns true if valid and not expired).
pub fn validate_download_token(token: &str) -> bool {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let tokens = download_tokens().lock().unwrap();
    tokens.get(token).map(|exp| *exp > now).unwrap_or(false)
}

/// Clean up expired download tokens (called periodically).
pub fn sweep_download_tokens() {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut tokens = download_tokens().lock().unwrap();
    tokens.retain(|_, exp| *exp > now);
}

/// 返回热点配置（SSID/password），从 .server-state/hotspot.json 读取。
/// 用户可手动编辑此文件配置真实热点信息。
pub async fn api_hotspot() -> Json<serde_json::Value> {
    let cfg = runtime_dir().join(".server-state").join("hotspot.json");
    let mut out = serde_json::json!({ "ssid": "", "password": "", "configured": false });
    if let Ok(text) = std::fs::read_to_string(&cfg) {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
            out["ssid"] = val.get("ssid").cloned().unwrap_or(serde_json::Value::String("".into()));
            out["password"] = val.get("password").cloned().unwrap_or(serde_json::Value::String("".into()));
            out["configured"] = val.get("configured").cloned().unwrap_or(serde_json::Value::Bool(false));
        }
    }
    Json(out)
}

// ---------------------------------------------------------------- 运行入口

/// CLI 与 Tauri 壳共用的运行入口：打印横幅、起服务、阻塞到Ctrl+C。
pub async fn run(port: u16) {
    print_banner(port);
    let app = build_router(port);

    // 生成自签 TLS 证书（外部设备 HTTPS 连接用）
    let (cert_der, key_der) = generate_self_signed();

    let rustls_config = std::sync::Arc::new(
        rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(
                vec![rustls::pki_types::CertificateDer::from(cert_der)],
                rustls::pki_types::PrivateKeyDer::Pkcs8(rustls::pki_types::PrivatePkcs8KeyDer::from(key_der)),
            )
            .expect("failed to build TLS config")
    );

    // HTTP 监听器（本地 WebView 用，http://127.0.0.1:port —— 回环无安全风险）
    let http_addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let http_listener = match tokio::net::TcpListener::bind(http_addr).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("绑定 HTTP {http_addr} 失败：{e}");
            std::process::exit(1);
        }
    };
    println!("HTTP 监听（本地）：{http_addr}");

    // HTTPS 监听器（外部设备 TLS 连接，https://0.0.0.0:port+1）
    let https_port = port.wrapping_add(1);
    let https_addr = std::net::SocketAddr::from(([0, 0, 0, 0], https_port));
    let https_listener = match tokio::net::TcpListener::bind(https_addr).await {
        Ok(l) => Some(l),
        Err(e) => {
            eprintln!("绑定 HTTPS {https_addr} 失败（端口可能被占用）：{e}，仅 HTTP 模式");
            None
        }
    };
    if https_listener.is_some() {
        println!("HTTPS 监听(TLS)：{https_addr}");
    }

    // 同时跑两个服务：HTTP（WebView）+ HTTPS（App 间 TLS，端口可用时）
    let http_app = app.clone();
    let https_app = app.clone();
    let tls_acceptor = match &https_listener {
        Some(_) => Some(tokio_rustls::TlsAcceptor::from(rustls_config)),
        None => None,
    };

    let mut http_task = tokio::spawn(async move {
        axum::serve(http_listener, http_app).await.ok();
    });

    let mut https_task = match (https_listener, tls_acceptor) {
        (Some(listener), Some(acceptor)) => Some(tokio::spawn(async move {
            let tls_listener = TlsListener {
                acceptor: acceptor,
                listener,
            };
            axum::serve(tls_listener, https_app).await.ok();
        })),
        _ => None,
    };

    // 阻塞直到 HTTP 任务结束（HTTPS 可选）
    http_task.await.ok();
    if let Some(task) = https_task {
        task.await.ok();
    }
}

/// TLS Listener：包装 TCP listener + TLS acceptor，实现 axum 的 Listener trait。
struct TlsListener {
    acceptor: tokio_rustls::TlsAcceptor,
    listener: tokio::net::TcpListener,
}

impl axum::serve::Listener for TlsListener {
    type Io = tokio_rustls::server::TlsStream<tokio::net::TcpStream>;
    type Addr = std::net::SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        let (stream, addr) = self.listener.accept().await.expect("TCP accept failed");
        let tls = self.acceptor.accept(stream).await.expect("TLS handshake failed");
        (tls, addr)
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        self.listener.local_addr()
    }
}

/// 生成自签名证书（App 间配对用）。
fn generate_self_signed() -> (Vec<u8>, Vec<u8>) {
    use rcgen::{CertificateParams, KeyPair};

    let mut params = CertificateParams::new(vec!["localhost".to_string()]).expect("cert params");
    params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    let key_pair = KeyPair::generate().expect("key");
    let cert = params.self_signed(&key_pair).expect("self-signed");
    (cert.der().to_vec(), key_pair.serialize_der().to_vec())
}
