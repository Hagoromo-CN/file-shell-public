//! lib.rs — 库入口
//!
//! 为什么要有这个文件：Tauri 桌面壳（以及未来的 Android/iOS 壳）
//! 直接把 file-shell 链进来当库用 —— 单进程跑后端 + 开窗口，
//! 不用 spawn 子进程。CLI（file-shell.exe）走 main.rs 薄壳复用同一套代码。

pub mod api;
pub mod chunked;
pub mod clipboard;
pub mod confirm;
pub mod filenames;
pub mod logger;
pub mod netinfo;

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};

// ---------------------------------------------------------------- 基础配置

pub const HOST: &str = "0.0.0.0"; // 关键：监听所有网卡。写 127.0.0.1 的话别的设备连不进来
pub const DEFAULT_PORT: u16 = 8765;
pub const CHUNK: usize = 1024 * 1024; // 1MB。读写文件分块，避免大文件把内存撑爆
pub const CHUNK_SIZE: usize = 2 * 1024 * 1024; // 分片上传协议的分片大小（与前端 app.js 一致）
pub const CHUNK_THRESHOLD: usize = 8 * 1024 * 1024; // 超过这个大小走分片通道（仅前端用）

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

/// T08: 会话 TTL 30min（4 次中断上传最多堵 30 分钟，不再是 2h）
pub const SESSION_TTL_SECS: f64 = 30.0 * 60.0;

/// 启动时清理残留会话：手机传了一半断线、程序被直接关掉，
/// .uploads 里会留下没拼完的分片。超过 TTL 的直接删。
/// T08: 纯函数 —— 可注入 root 与 now，便于单测（无全局、无 env）。
/// R 返回值 = 实际删除的目录数，便于调用方记录与测试断言。
pub fn sweep_sessions_at(root: &Path, now: SystemTime, ttl_secs: f64) -> usize {
    let mut removed = 0;
    let uploads = root.join(".uploads");
    if !uploads.is_dir() {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(&uploads) else {
        return 0;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        // R2.1: manifest staging dirs (_pending) are not sessions
        if name.is_empty() || name.starts_with('.') || name.starts_with('_') {
            continue;
        }
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            if let Ok(mtime) = meta.modified() {
                // now - mtime = 目录距今多少秒（duration_since 要求 self >= earlier）
                if let Ok(age) = now.duration_since(mtime) {
                    if age.as_secs_f64() > ttl_secs {
                        if std::fs::remove_dir_all(&path).is_ok() {
                            removed += 1;
                        }
                    }
                }
            }
        }
    }
    removed
}

pub fn sweep_stale_sessions() {
    let _ = sweep_sessions_at(&runtime_dir(), SystemTime::now(), SESSION_TTL_SECS);
}

/// C8: sweep staging dirs older than 24h (runtime/staging/<id>)
/// Also cleans legacy .staging-* leftovers in downloads (one-time compat)
pub fn sweep_staging() {
    let now = std::time::SystemTime::now();
    let ttl = std::time::Duration::from_secs(24 * 3600);

    // New location: runtime/staging/<id>
    let staging_root = runtime_dir().join("staging");
    if staging_root.is_dir() {
        if let Ok(entries) = std::fs::read_dir(&staging_root) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_dir() {
                    continue;
                }
                if let Ok(meta) = entry.metadata() {
                    if let Ok(mtime) = meta.modified() {
                        if now
                            .duration_since(mtime)
                            .map(|age| age > ttl)
                            .unwrap_or(false)
                        {
                            let _ = std::fs::remove_dir_all(&path);
                        }
                    }
                }
            }
        }
    }

    // Legacy location: downloads/.staging-<id> (one-time cleanup)
    if let Ok(dl) = crate::download_dir().read_dir() {
        for entry in dl.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(".staging-") && name != ".staging-" {
                let path = entry.path();
                if path.is_dir() {
                    // Legacy dirs: remove unconditionally (they're from old versions)
                    let _ = std::fs::remove_dir_all(&path);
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
    (start..start.saturating_add(30))
        .find(|port| std::net::TcpListener::bind((HOST, *port)).is_ok())
}

// ---------------------------------------------------------------- 启动横幅

pub fn print_banner(port: u16, ext_enabled: bool) {
    let ips = netinfo::get_local_ips();
    let pin = load_or_create_pin();
    let ext_port = port.wrapping_add(1);
    println!("{}", "-".repeat(58));
    println!("  File Shell 已启动（Rust 后端）");
    println!("{}", "-".repeat(58));
    println!("  本机名称 : {}", netinfo::get_hostname());
    println!("  存放目录 : {}", download_dir().display());
    println!("  服务器 PIN : {pin}  ← 对端设备访问时需要");
    println!();
    // U9: external address block only when ext port actually bound
    if ext_enabled {
        if !ips.is_empty() {
            println!("  在【另一台设备】打开下面任一地址（HTTP 明文，仅可信局域网）：");
            for (i, ip) in ips.iter().enumerate() {
                let mark = if i == 0 { " ← 优先试这个" } else { "" };
                println!("    {}. http://{}:{}{}", i + 1, ip, ext_port, mark);
            }
        } else {
            println!("  ⚠ 没有检测到可用的局域网地址。");
            println!("    请确认热点已开启、且本机已连上该热点。");
        }
    } else {
        println!("  External 未启用（端口被占用），仅本机可用");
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
    /// T06: true = external（无鉴权面）；/api/info 据此脱敏
    pub external: bool,
}

/// 收到的文件目录（全局可切换：/api/dir 接口改它，UI 让用户自选）。
///   初始化优先级：download-dir.txt 配置文件 > FILE_SHELL_DIR 环境变量
///   > 项目根 downloads（桌面缺省）。
/// > 切换后写回 download-dir.txt，重启保持。
static DOWNLOAD_DIR: std::sync::RwLock<Option<PathBuf>> = std::sync::RwLock::new(None);

// T1.1: allow_root -- first-run records parent of download_dir as the only writable root.
// api_dir_set only accepts paths under allow_root.
static ALLOW_ROOT: std::sync::RwLock<Option<PathBuf>> = std::sync::RwLock::new(None);

/// T1.1: get or init allow_root (parent of current download_dir).
fn allow_root() -> PathBuf {
    if let Some(root) = ALLOW_ROOT.read().unwrap().clone() {
        return root;
    }
    let dl = download_dir();
    let root = dl.parent().unwrap_or(&dl).to_path_buf();
    *ALLOW_ROOT.write().unwrap() = Some(root.clone());
    root
}

/// U1.0: 测试接缝 —— allow_root 一旦冻结就无法重置，会让后续用例全部看到 403。
pub fn reset_allow_root() {
    *ALLOW_ROOT.write().unwrap() = None;
}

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
                    logger::log(
                        logger::Level::Info,
                        "下载目录",
                        &format!("配置文件指定：{text}"),
                    );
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

/// 切换下载目录（/api/dir POST）：T1.1 whitelist -- only under allow_root.
pub async fn api_dir_set(Json(body): Json<DirBody>) -> Json<serde_json::Value> {
    let dir = body.dir.trim().to_string();
    if dir.is_empty() {
        return Json(serde_json::json!({"ok": false, "detail": "目录不能为空"}));
    }
    let path = PathBuf::from(&dir);
    // T04: 按分量判断 —— 旧 dir.contains("..") 会拒掉 /home/a..b 这类合法目录
    if path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Json(serde_json::json!({"ok": false, "detail": "不允许路径穿越"}));
    }
    // T1.1: whitelist -- only allow paths under allow_root
    let root = allow_root();
    if !path.starts_with(&root) {
        crate::logger::log(
            crate::logger::Level::Info,
            "DIR_DENIED",
            &format!(
                "dir change denied (not under allow_root {}): {}",
                root.display(),
                dir
            ),
        );
        return Json(serde_json::json!({"ok": false, "detail": "目录不在允许范围内"}));
    }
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

/// T3.1: Server-side directory browser. GET /api/dir/list?path=<abs>
/// Only on local router, PIN required, navigable within allow_root.
pub async fn api_dir_list(
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Result<Json<serde_json::Value>, Response> {
    let path_str = params.get("path").cloned().unwrap_or_default();
    let path = PathBuf::from(&path_str);
    let root = allow_root();

    // U1: 与 api_dir_set 同口径 —— 任何 ParentDir 组件一律拒绝
    if path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(api_error(StatusCode::FORBIDDEN, "不允许路径穿越"));
    }
    // U1: 白名单（保留原判断，不得删除）
    if !path.starts_with(&root) {
        return Err(api_error(StatusCode::FORBIDDEN, "目录不在允许范围内"));
    }

    // List subdirectories
    let mut dirs = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&path) {
        for entry in entries.flatten() {
            if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                let name = entry.file_name().to_string_lossy().into_owned();
                dirs.push(name);
            }
        }
    }
    dirs.sort();
    let parent = path
        .parent()
        .filter(|p| p.starts_with(&root))
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    Ok(Json(serde_json::json!({
        "path": path_str,
        "parent": parent,
        "dirs": dirs,
        "root": root.to_string_lossy().to_string(),
    })))
}

/// 设置服务器 PIN（/api/pin/set POST）：6 位数字，写盘 + 更新全局。
pub async fn api_pin_set(Json(body): Json<PinSetBody>) -> Json<serde_json::Value> {
    let pin = body.pin.trim().to_string();
    if !(pin.len() == 6 && pin.chars().all(|c| c.is_ascii_digit())) {
        return Json(serde_json::json!({"ok": false, "detail": "PIN 必须是 6 位数字"}));
    }
    let _old_pin = SERVER_PIN.lock().unwrap().clone();
    let _ = std::fs::create_dir_all(pin_file().parent().unwrap());
    let _ = std::fs::write(pin_file(), &pin);
    *SERVER_PIN.lock().unwrap() = Some(pin.clone());
    // C6: audit log WITHOUT old PIN value (old PIN was valid until this moment,
    // writing it into a plaintext log file = leaving credentials behind)
    crate::logger::log(crate::logger::Level::Info, "PIN_CHANGED", "PIN changed");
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
    build_router_with_state(port)
}

/// T1.2: Router builder with explicit PIN state (for testability).
/// Tests can call this directly without going through build_router's
/// side effects (sweep/init/load_or_create_pin).
pub fn build_router_with_state(port: u16) -> Router {
    let pin_gate = axum::middleware::from_fn(pin_gate_middleware);
    let big_body = axum::extract::DefaultBodyLimit::max(16 * 1024 * 1024);
    Router::new()
        .route("/", get(api::index))
        .route("/static/{path}", get(api::static_files))
        .route("/api/info", get(api::info))
        .route("/api/pin", get(api_pin))
        .route("/api/hotspot", get(api_hotspot))
        .route(
            "/api/download-token",
            get(api_download_token).layer(pin_gate.clone()),
        )
        .route("/api/logs", get(logger::api_logs).layer(pin_gate.clone()))
        .route("/api/pin/set", post(api_pin_set).layer(pin_gate.clone()))
        .route("/api/dir", post(api_dir_set).layer(pin_gate.clone()))
        .route("/api/dir/list", get(api_dir_list).layer(pin_gate.clone()))
        .route("/api/files", get(api::list_files).layer(pin_gate.clone()))
        .route(
            "/api/auth/check",
            get(api::auth_check).layer(pin_gate.clone()),
        )
        .route(
            "/api/upload",
            post(api::upload).layer(big_body).layer(pin_gate.clone()),
        )
        .route(
            "/api/upload/chunk",
            post(chunked::upload_chunk)
                .layer(big_body)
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
        .route("/download/{filename}", get(api::download))
        .layer(axum::middleware::from_fn(logger::request_log_middleware))
        .layer(axum::middleware::from_fn(cors_local))
        .with_state(AppState {
            port,
            external: false,
        })
}

/// T0.1: Local CORS -- only allow 127.0.0.1/localhost origins (echo Origin, not *).
/// R-1: never return Access-Control-Allow-Origin: * on local routes.
async fn cors_local(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    // OPTIONS preflight -> 204 immediately
    if request.method() == axum::http::Method::OPTIONS {
        let origin = request.headers().get("origin").cloned();
        // T07: 端口不限（Tauri 用随机端口），但只认回环主机
        let is_allowed = origin
            .as_ref()
            .map(|o| is_loopback_origin(o.to_str().unwrap_or("")))
            .unwrap_or(false);
        if !is_allowed {
            return (
                axum::http::StatusCode::FORBIDDEN,
                [(axum::http::header::VARY, "Origin")],
            )
                .into_response();
        }
        let mut response = (
            axum::http::StatusCode::NO_CONTENT,
            axum::body::Body::empty(),
        )
            .into_response();
        if let Some(o) = origin {
            response
                .headers_mut()
                .insert(axum::http::header::ACCESS_CONTROL_ALLOW_ORIGIN, o);
        }
        response.headers_mut().insert(
            axum::http::header::ACCESS_CONTROL_ALLOW_METHODS,
            axum::http::HeaderValue::from_static("GET, POST, OPTIONS"),
        );
        response.headers_mut().insert(
            axum::http::header::ACCESS_CONTROL_ALLOW_HEADERS,
            // T07.1: x-fs-shell 已无语义（T00 删了豁免），不再列入白名单
            axum::http::HeaderValue::from_static("x-pin, x-download-token, content-type"),
        );
        return response;
    }
    // N3: extract origin from REQUEST before next.run() consumes it
    let origin = request.headers().get("origin").cloned();
    let mut response = next.run(request).await;
    if let Some(o) = origin {
        // T07: 端口不限（Tauri 用随机端口），但只认回环主机
        if is_loopback_origin(o.to_str().unwrap_or("")) {
            response
                .headers_mut()
                .insert(axum::http::header::ACCESS_CONTROL_ALLOW_ORIGIN, o);
        }
    }
    response
}

/// N3: External CORS -- no ACAO at all (external page is same-origin, no need for ACAO).
async fn cors_external(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    if request.method() == axum::http::Method::OPTIONS {
        // N3: no ACAO: * on external -- just 204 with methods/headers
        let mut response = (
            axum::http::StatusCode::NO_CONTENT,
            axum::body::Body::empty(),
        )
            .into_response();
        response.headers_mut().insert(
            axum::http::header::ACCESS_CONTROL_ALLOW_METHODS,
            axum::http::HeaderValue::from_static("GET, POST, OPTIONS"),
        );
        response.headers_mut().insert(
            axum::http::header::ACCESS_CONTROL_ALLOW_HEADERS,
            axum::http::HeaderValue::from_static("x-download-token, content-type"),
        );
        return response;
    }
    let response = next.run(request).await;
    // N3: no ACAO on external -- prevents info leak (hostname/IP/download_dir)
    response
}

/// T0.2/T07: External-facing router -- SENDER-SIDE ONLY.
/// External port (0.0.0.0:port+1) exposes only: /, /static, /api/info,
/// /api/upload/request, /api/upload/chunk, /api/upload/status, /api/upload/commit.
/// T07: 下载端点已从 external 删除（D-1: 外部只做发送；下载仅 local 端口）。
/// All data endpoints require PIN gate.
/// NOT exposed: /api/pin, /api/hotspot, /api/logs, /api/pin/set, /api/dir,
/// /api/files, /api/upload (single), /api/upload/requests, /api/upload/confirm,
/// /api/clipboard, /api/clipboard/send, /api/download-token.
pub fn build_external_router(port: u16) -> Router {
    let pin_gate = axum::middleware::from_fn(pin_gate_middleware);
    let big_body = axum::extract::DefaultBodyLimit::max(16 * 1024 * 1024);
    Router::new()
        .route("/", get(api::index))
        .route("/static/{path}", get(api::static_files))
        .route("/api/info", get(api::info))
        // T01a: PIN 校验专用端点（external 页面在知道 PIN 前就要能校验）
        .route(
            "/api/auth/check",
            get(api::auth_check).layer(pin_gate.clone()),
        )
        // Sender-side upload endpoints (require PIN)
        .route(
            "/api/upload/request",
            post(confirm::upload_request).layer(pin_gate.clone()),
        )
        .route(
            "/api/upload/chunk",
            post(chunked::upload_chunk)
                .layer(big_body)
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
        // T07: /download 已从 external 删除（D-1: 外部只做发送；下载仅 local 端口）
        .layer(axum::middleware::from_fn(logger::request_log_middleware))
        .layer(axum::middleware::from_fn(cors_external))
        .with_state(AppState {
            port,
            external: true,
        })
}

/// 服务端统一错误：转成 axum 的 (StatusCode, Json) 响应。
pub fn api_error(status: StatusCode, detail: &str) -> Response {
    let body = serde_json::json!({ "detail": detail });
    (status, Json(body)).into_response()
}

/// T02: 带机器可判别 code 的错误 —— 前端必须能区分"缺 sha"与"缺分片（可续传）"，
/// 两者的裸 400 会让发送端把"缺 sha"当成"还没传完"而无限重试。
pub fn api_error_code(status: StatusCode, detail: &str, code: &str) -> Response {
    (
        status,
        Json(serde_json::json!({ "detail": detail, "code": code })),
    )
        .into_response()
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
/// T1.4: CSPRNG for PIN generation (getrandom), multi-round mixing for fallback.
fn rand_below(n: u64) -> u64 {
    // Try CSPRNG first
    let mut buf = [0u8; 8];
    if getrandom::fill(&mut buf).is_ok() {
        let val = u64::from_le_bytes(buf);
        return val % n.max(1);
    }
    // Fallback: time + pid + multi-round LCG (less secure but functional)
    let t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id() as u128;
    let mut mixed = t
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    mixed = mixed.wrapping_add(pid.wrapping_mul(2862933555777941757));
    mixed = mixed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    mixed = mixed
        .wrapping_mul(2862933555777941757)
        .wrapping_add(3037000493);
    (mixed % (n.max(1) as u128)) as u64
}

// ---- T1.4: PIN rate limiting (per-IP) ----
use std::collections::HashMap;
use std::net::SocketAddr;
// U17: 条目 = (fail_count, lock_until_ts, last_fail_ts)
type PinFailEntry = (u32, u64, u64);
static PIN_FAILS: OnceLock<Mutex<HashMap<String, PinFailEntry>>> = OnceLock::new();
// key = IP string, value = (fail_count, lock_until_ts, last_fail_ts)

fn pin_fails() -> &'static Mutex<HashMap<String, PinFailEntry>> {
    PIN_FAILS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// U2: 全局失败窗口 —— 防"每个请求换一个 IP"绕过 per-IP 锁定
static PIN_GLOBAL: Mutex<(u32, u64)> = Mutex::new((0, 0)); // (count, window_start)
const PIN_GLOBAL_MAX: u32 = 20;
const PIN_GLOBAL_WINDOW_SECS: u64 = 60;
const PIN_GLOBAL_LOCK_SECS: u64 = 30;
/// U17: 1..4 次的"部分失败"条目回收 TTL（不得小于全局窗口 60s）
const PIN_FAIL_TTL_SECS: u64 = 300;

/// U2: 卡内形态为 now_secs() -> u64；本文件已有 now_secs() -> f64（clipboard/confirm 在用），
/// 故改名 now_secs_u64，语义与卡的助手完全一致（返回 Unix 秒）。
fn now_secs_u64() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 全局是否处于锁定窗口
fn pin_global_locked() -> bool {
    let g = PIN_GLOBAL.lock().unwrap();
    g.0 >= PIN_GLOBAL_MAX && now_secs_u64() < g.1 + PIN_GLOBAL_LOCK_SECS
}

/// 记录一次全局失败（窗口过期自动重置）
fn pin_record_global_failure() {
    let now = now_secs_u64();
    let mut g = PIN_GLOBAL.lock().unwrap();
    // U2.1: 锁定窗口过后必须立刻清零重来 —— 否则计数停在 >MAX 上永远不会再等于 MAX，
    //       出现"锁定到期后到窗口到期前"的 30s 全程放行（dead zone）。
    let lock_expired = g.0 >= PIN_GLOBAL_MAX && now >= g.1 + PIN_GLOBAL_LOCK_SECS;
    let window_expired = g.0 < PIN_GLOBAL_MAX && now >= g.1 + PIN_GLOBAL_WINDOW_SECS;
    if lock_expired || window_expired {
        *g = (0, now);
    }
    g.0 += 1;
    if g.0 >= PIN_GLOBAL_MAX {
        g.1 = now;
        logger::log(
            logger::Level::Info,
            "PIN 全局失败达到阈值",
            &format!("count={}", g.0),
        );
    }
}

/// 清空限速状态（供 sweep 与测试使用）
pub fn reset_pin_limits() {
    pin_fails().lock().unwrap().clear();
    *PIN_GLOBAL.lock().unwrap() = (0, 0);
}

/// U17: 回收"已解锁 且 超过 TTL 没再失败"的条目；返回回收条数
pub fn purge_pin_fails_at(now: u64) -> usize {
    let mut fails = pin_fails().lock().unwrap();
    let before = fails.len();
    fails.retain(|_, (count, lock_until, last)| {
        *count > 0 && now.saturating_sub(*last) < PIN_FAIL_TTL_SECS || now < *lock_until
    });
    before - fails.len()
}

/// U17: 可观测接缝（与 U7.1 的 writer_spawn_count 同性质，仅供自检/测试）
pub fn pin_fail_entry_count() -> usize {
    pin_fails().lock().unwrap().len()
}

fn purge_pin_fails() {
    let _ = purge_pin_fails_at(now_secs_u64());
}

/// U3: /download 复用同一套限速（全局或 per-IP 任一锁定即拒）
pub fn pin_locked_for(ip: &str) -> bool {
    pin_global_locked() || pin_check_locked(ip)
}

/// U3: 记录一次 /download 鉴权失败（per-IP + 全局）
pub fn pin_record_failure_for(ip: &str) {
    pin_record_failure_ip(ip);
    pin_record_global_failure();
}

/// U3: 记录一次 /download 鉴权成功（清该 IP 计数）
pub fn pin_record_success_for(ip: &str) {
    pin_record_success_ip(ip);
}

/// Check if IP is locked out. Returns true = locked.
fn pin_check_locked(ip: &str) -> bool {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let fails = pin_fails().lock().unwrap();
    fails
        .get(ip)
        .map(|(_, until, _)| *until > now)
        .unwrap_or(false)
}

/// Record a failure. After 5 consecutive failures, lock for 60 seconds.
fn pin_record_failure_ip(ip: &str) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut fails = pin_fails().lock().unwrap();
    let entry = fails.entry(ip.to_string()).or_insert((0, 0, 0));
    entry.0 += 1;
    entry.2 = now; // U17: 最后失败时刻（供 TTL 回收）
    if entry.0 >= 5 {
        entry.1 = now + 60;
        entry.0 = 0; // reset count after lock
        logger::log(logger::Level::Info, &format!("PIN lockout for IP {ip}"), "");
    }
}

/// Record a success. Clear failure count for IP.
fn pin_record_success_ip(ip: &str) {
    let mut fails = pin_fails().lock().unwrap();
    fails.remove(ip);
}

/// T2.2 / P2-2: constant-time PIN comparison (length is fixed at 6 digits, so length leak is moot).
pub fn pin_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.as_bytes()
        .iter()
        .zip(b.as_bytes())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y))
        == 0
}

/// U2: 唯一 IP 来源（tags: 供 require_pin 与 /download 共用）。
/// 只信 ConnectInfo；取不到时用固定键（Tauri/测试/回环）。
/// 禁止读 x-forwarded-for —— 服务直连，无反向代理，该头不可信。
pub fn ip_of(connect: Option<axum::extract::ConnectInfo<SocketAddr>>) -> String {
    connect
        .map(|ci| ci.0.ip().to_string())
        .unwrap_or_else(|| "loopback".to_string())
}

fn client_ip(request: &axum::extract::Request) -> String {
    ip_of(
        request
            .extensions()
            .get::<axum::extract::ConnectInfo<SocketAddr>>()
            .cloned(),
    )
}

/// PIN 门禁中间件：除 /api/info 与 /api/pin 外的接口都要带正确的
/// `x-pin` 请求头，否则 403。T1.4: per-IP rate limiting + constant-time compare + fail-closed.
pub async fn require_pin(
    pin: &str,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let ip = client_ip(&request);
    let provided = request
        .headers()
        .get("x-pin")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");

    // U2.2: 先做常量时间比较 —— 锁定只作用于"失败"，永不挡住持正确 PIN 的合法客户端。
    if pin_eq(provided, pin) {
        pin_record_success_ip(&ip);
        return next.run(request).await;
    }
    // U2: 全局窗口 —— 换 IP 也绕不过全局阈值
    if pin_global_locked() {
        return api_error(
            StatusCode::TOO_MANY_REQUESTS,
            "PIN 尝试次数过多，请稍后再试",
        );
    }
    // U2: per-IP 锁定
    if pin_check_locked(&ip) {
        return api_error(
            StatusCode::TOO_MANY_REQUESTS,
            "PIN 尝试次数过多，请 60 秒后再试",
        );
    }
    pin_record_failure_ip(&ip);
    pin_record_global_failure();
    api_error(
        StatusCode::FORBIDDEN,
        "PIN 校验失败：需要服务器 PIN 才能操作",
    )
}

/// 全局 PIN（启动时初始化；/api/pin/set 可运行时修改 —— 用 Mutex
/// 因为 static 里的 OnceLock 没法可变借用）。
static SERVER_PIN: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// PIN 门禁中间件本体（命名函数，from_fn 直接引用）。
/// T1.4: fail-closed -- SERVER_PIN not set = reject all (not allow all).
async fn pin_gate_middleware(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let pin = SERVER_PIN.lock().unwrap().clone();
    match pin {
        Some(p) => require_pin(&p, request, next).await,
        None => api_error(StatusCode::SERVICE_UNAVAILABLE, "PIN 未初始化"),
    }
}

/// T00/T07: 只认回环来源 —— 主机名必须是 127.0.0.1 / localhost / [::1]，端口不限
/// （Tauri 用随机端口，写死 8765 会把桌面端自身挡在外面）。
fn is_loopback_origin(o: &str) -> bool {
    let rest = match o.strip_prefix("http://") {
        Some(r) => r,
        None => return false,
    };
    let host = rest.split('/').next().unwrap_or("");
    let host = host.split(':').next().unwrap_or("");
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

/// 返回当前 PIN（UI 显示用）。T00: 只允许回环对端读取 ——
/// 旧逻辑"无 Origin 即放行"等于把 PIN 明文暴露给局域网任意客户端（curl 就能读走）。
pub async fn api_pin(
    connect: Option<axum::extract::Extension<axum::extract::ConnectInfo<SocketAddr>>>,
    headers: axum::http::HeaderMap,
) -> axum::response::Response {
    let ip = ip_of(connect.map(|axum::extract::Extension(ci)| ci));
    // T00: 取不到 ConnectInfo（单测/oneshot）时按 loopback 处理，与 ip_of 的既有约定一致
    if ip != "loopback" && ip != "127.0.0.1" && ip != "::1" {
        return api_error(axum::http::StatusCode::FORBIDDEN, "PIN 仅限本机读取");
    }
    let origin = headers.get("origin").cloned();

    // T00: 删除 x-fs-shell 豁免 —— 该头前端从不发送，任何人自加即可绕过白名单。
    let allowed = match origin {
        Some(o) => {
            let o_str = o.to_str().unwrap_or("");
            is_loopback_origin(o_str)
        }
        None => true,
    };

    // N1: Sec-Fetch-Site: if present and "cross-site", always 403
    if let Some(sfs) = headers.get("sec-fetch-site").and_then(|v| v.to_str().ok()) {
        if sfs == "cross-site" {
            return api_error(axum::http::StatusCode::FORBIDDEN, "PIN 仅限同源访问");
        }
    }

    if !allowed {
        return api_error(axum::http::StatusCode::FORBIDDEN, "PIN 仅限同源访问");
    }
    let body = serde_json::json!({ "pin": load_or_create_pin() });
    (
        axum::http::StatusCode::OK,
        [(axum::http::header::CACHE_CONTROL, "no-store")],
        Json(body),
    )
        .into_response()
}

// ---- T3.1/T04: Download token (short-lived, bound to filename, one-time) ----
// Token is valid for 5 minutes, bound to a specific filename, one-time use.
/// T04: Range 续传共享一份字节预算 = file_size * 3 / 2（D-C）。
/// 1.5 倍 = 容忍 iOS 一次半的断线重试；再多就是重复下载，必须作废。
const RANGE_BUDGET_NUM: u64 = 3;
const RANGE_BUDGET_DEN: u64 = 2;

/// T04: token 条目 = (文件名, 过期, 已服务字节)。
pub struct TokenEntry {
    pub file: String,
    pub exp: u64,
    pub served: u64,
}

static DOWNLOAD_TOKENS: OnceLock<Mutex<HashMap<String, TokenEntry>>> = OnceLock::new();

fn download_tokens() -> &'static Mutex<HashMap<String, TokenEntry>> {
    DOWNLOAD_TOKENS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Generate a short-lived download token bound to a filename.
/// Requires PIN (enforced by pin_gate middleware on the route).
/// Token is one-time use: consumed on first /download request.
pub async fn api_download_token(
    axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>,
) -> Json<serde_json::Value> {
    let filename = q.get("filename").cloned().unwrap_or_default();
    if filename.is_empty() {
        return Json(serde_json::json!({ "ok": false, "detail": "filename required" }));
    }
    // CSPRNG token (getrandom)
    let mut buf = [0u8; 16];
    if getrandom::fill(&mut buf).is_err() {
        return Json(serde_json::json!({ "ok": false, "detail": "token 生成失败" }));
    }
    let token: String = buf.iter().map(|b| format!("{:02x}", b)).collect();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut tokens = download_tokens().lock().unwrap();
    tokens.insert(
        token.clone(),
        TokenEntry {
            file: filename,
            exp: now + 300,
            served: 0,
        },
    ); // 5 min expiry, bound to filename
    tokens.retain(|_, e| e.exp > now); // clean expired
    Json(serde_json::json!({ "token": token, "expires_in": 300 }))
}

/// T8: look up a download token WITHOUT consuming it (peek).
pub fn peek_download_token(token: &str) -> Option<String> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let tokens = download_tokens().lock().unwrap();
    match tokens.get(token) {
        Some(e) if e.exp > now => Some(e.file.clone()),
        _ => None,
    }
}

/// U6: 单次加锁内完成"绑定校验 + 消费"。返回 false = token 无效/已过期/不在本文件名/已被并发方消费。
/// 调用点只能有一处：文件确实存在、即将开始传输之前（非 Range 整文件 GET）。
pub fn consume_if_matches(token: &str, filename: &str) -> bool {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut tokens = download_tokens().lock().unwrap();
    match tokens.get(token) {
        Some(e) if e.exp > now && e.file == filename => {
            tokens.remove(token);
            true
        }
        Some(e) if e.exp <= now => {
            tokens.remove(token);
            false
        }
        _ => false,
    }
}

/// T04: Range 记账。返回 true = 放行；false = 超预算 → 立即移除 token 并拒。
/// 单锁 TOCTOU-safe（与 U6 同性质）；预算 = file_size * 3 / 2（整数饱和）。
pub fn charge_range_bytes(token: &str, filename: &str, n: u64, file_size: u64) -> bool {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let budget = file_size.saturating_mul(RANGE_BUDGET_NUM) / RANGE_BUDGET_DEN;
    let budget = budget.max(1);
    let mut tokens = download_tokens().lock().unwrap();
    match tokens.get_mut(token) {
        Some(e) if e.exp > now && e.file == filename => {
            let next = e.served.saturating_add(n);
            if next > budget {
                tokens.remove(token); // fail-closed：超一次就作废，不给第二次机会
                false
            } else {
                e.served = next;
                true
            }
        }
        Some(_) => {
            tokens.remove(token);
            false
        }
        None => false,
    }
}

/// Clean up expired download tokens (called periodically).
pub fn sweep_download_tokens() {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut tokens = download_tokens().lock().unwrap();
    tokens.retain(|_, e| e.exp > now);
}

/// 返回热点配置（SSID/password），从 .server-state/hotspot.json 读取。
/// 用户可手动编辑此文件配置真实热点信息。
pub async fn api_hotspot() -> Json<serde_json::Value> {
    let cfg = runtime_dir().join(".server-state").join("hotspot.json");
    let mut out = serde_json::json!({ "ssid": "", "password": "", "configured": false });
    if let Ok(text) = std::fs::read_to_string(&cfg) {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
            out["ssid"] = val
                .get("ssid")
                .cloned()
                .unwrap_or(serde_json::Value::String("".into()));
            out["password"] = val
                .get("password")
                .cloned()
                .unwrap_or(serde_json::Value::String("".into()));
            out["configured"] = val
                .get("configured")
                .cloned()
                .unwrap_or(serde_json::Value::Bool(false));
        }
    }
    Json(out)
}

// ---------------------------------------------------------------- 运行入口

/// CLI 与 Tauri 壳共用的运行入口：打印横幅、起服务、阻塞到Ctrl+C。
pub async fn run(port: u16) {
    let app = build_router(port);

    // C8: periodic sweep loop (every 5 min) -- stale sessions, pending, tokens, staging
    {
        let sweep_interval = std::time::Duration::from_secs(5 * 60);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(sweep_interval).await;
                sweep_stale_sessions();
                confirm::sweep_stale_pending();
                sweep_download_tokens();
                sweep_staging();
                purge_pin_fails();
            }
        });
    }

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

    // External 监听器（外部设备连接，http://0.0.0.0:port+1）
    // T0.2: external port serves build_external_router (sender-side only)
    let ext_port = port.wrapping_add(1);
    let ext_addr = std::net::SocketAddr::from(([0, 0, 0, 0], ext_port));
    let ext_listener = match tokio::net::TcpListener::bind(ext_addr).await {
        Ok(l) => Some(l),
        Err(e) => {
            eprintln!("绑定 external {ext_addr} 失败（端口可能被占用）：{e}，仅本地模式");
            None
        }
    };
    // U9: 横幅必须在端口绑定结果之后打印，否则 ext 端口被占时仍展示不可用 URL
    match ext_listener.is_some() {
        true => println!("External 监听：{ext_addr}（发送侧接口）"),
        false => println!("External 端口 {ext_port} 被占用，仅本地模式"),
    }
    print_banner(port, ext_listener.is_some());

    // 同时跑两个服务：HTTP localhost（ALL endpoints）+ External HTTP（发送侧 only）
    let http_app = app.clone();
    let ext_app = build_external_router(port);

    let http_task = tokio::spawn(async move {
        axum::serve(
            http_listener,
            http_app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .ok();
    });

    let ext_task = ext_listener.map(|listener| {
        tokio::spawn(async move {
            axum::serve(
                listener,
                ext_app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
            .ok();
        })
    });

    // 阻塞直到 HTTP 任务结束（External 可选）
    http_task.await.ok();
    if let Some(task) = ext_task {
        task.await.ok();
    }
}
