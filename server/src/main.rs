//! main.rs — File Shell 传输引擎（Rust 重写版）
//!
//! 它做四件事：
//!     1. 提供一个网页，让任何设备用浏览器打开就能传文件
//!     2. 接收对方发来的文件（小文件单发 / 大文件分片续传），存到 downloads
//!     3. 把已收到的文件列出来，供对方下载（支持 Range 断点续传）
//!     4. 告诉前端"我这台机器的访问地址是什么"
//!
//! 为什么用 Rust 而不是 Python：
//!     桌面线（Tauri 壳）要一个可嵌入的库，移动线（Android/iOS 服务器）
//!     根本没有可用的 Python 运行时 —— 后端重写成 Rust 后，
//!     桌面直接链进 Tauri，移动端复用同一套代码，Python 依赖整个删掉。
//!     核心逻辑只有 ~500 行，重写成本远低于长期维护两套后端的债。
//!
//! 怎么运行：
//!     cargo run --release              （或 server/file-shell.exe）
//!     浏览器打开 http://127.0.0.1:8765

#![allow(dead_code)] // 一些函数在测试中用到，release 编译时允许未引用

mod netinfo;
mod filenames;
mod api;
mod chunked;
mod confirm;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::{
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde_json;

// ---------------------------------------------------------------- 基础配置

/// 收到的文件存哪里。打包后由 Tauri 壳通过 FILE_SHELL_DIR 指定
///（打包目录只读，不能往里写用户数据），缺省用项目下 downloads。
pub fn download_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("FILE_SHELL_DIR") {
        return PathBuf::from(dir);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("downloads")
}

const HOST: &str = "0.0.0.0"; // 关键：监听所有网卡。写 127.0.0.1 的话别的设备连不进来
const DEFAULT_PORT: u16 = 8765;
const CHUNK: usize = 1024 * 1024; // 1MB。读写文件分块，避免大文件把内存撑爆
pub const CHUNK_SIZE: usize = 2 * 1024 * 1024;   // 分片上传协议的分片大小（与前端 app.js 一致）
const CHUNK_THRESHOLD: usize = 8 * 1024 * 1024;   // 超过这个大小走分片通道（仅前端用）

/// 启动时清理残留会话：手机传了一半断线、程序被直接关掉，
/// .uploads 里会留下没拼完的分片。超过 24 小时的直接删。
fn sweep_stale_sessions() {
    let uploads = dirs_uploads();
    if !uploads.is_dir() {
        return;
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let ttl: u64 = 24 * 3600;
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
                    if let Ok(age) = mtime.duration_since(SystemTime::now()) {
                        let age = if age.as_secs() > ttl { age.as_secs() - ttl } else { 0 };
                        if age + ttl < now {
                            let _ = std::fs::remove_dir_all(&path);
                        }
                    }
                }
            }
        }
    }
}

fn dirs_uploads() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join(".uploads")
}

// ---------------------------------------------------------------- 端口探测

/// 从 start 开始找一个没被占用的端口（最多试 30 个）。
fn pick_port(start: u16) -> Option<u16> {
    for port in start..(start.saturating_add(30)) {
        if std::net::TcpListener::bind((HOST, port)).is_ok() {
            return Some(port);
        }
    }
    None
}

// ---------------------------------------------------------------- 启动横幅

fn print_banner(port: u16) {
    let ips = netinfo::get_local_ips();
    println!("{}", "-".repeat(58));
    println!("  File Shell 已启动（Rust 后端）");
    println!("{}", "-".repeat(58));
    println!("  本机名称 : {}", netinfo::get_hostname());
    println!("  存放目录 : {}", download_dir().display());
    println!();
    if !ips.is_empty() {
        println!("  在【另一台设备】的浏览器里打开下面任一地址：");
        for (i, ip) in ips.iter().enumerate() {
            let mark = if i == 0 { " ← 优先试这个" } else { "" };
            println!("    {}. http://{}:{}{}", i + 1, ip, port, mark);
        }
    } else {
        println!("  ⚠ 没有检测到可用的局域网地址。");
        println!("    请确认热点已开启、且本机已连上该热点。");
    }
    println!();
    println!("  本机自测： http://127.0.0.1:{}", port);
    println!("  按 Ctrl + C 停止服务");
    println!("{}", "-".repeat(58));
    println!();
}

// ---------------------------------------------------------------- 组装路由

#[derive(Clone)]
struct AppState {
    /// 下载目录。跨线程共享用 Arc 包一层（axum State 要求 Clone）。
    dir: Arc<PathBuf>,
    /// 实际监听端口（/api/info 要告诉前端）
    port: u16,
}

pub fn build_router(port: u16) -> Router {
    sweep_stale_sessions();
    confirm::sweep_stale_pending();
    // axum 的 Multipart 提取器默认把请求体限到 2MB。分片通道的单请求 =
    // 表单字段 + ≤2MB 分片，单发通道按前端契约 <8MB，路由级放宽到 16MB。
    let big_body = axum::extract::DefaultBodyLimit::max(16 * 1024 * 1024);
    Router::new()
        .route("/", get(api::index))
        .route("/static/{path}", get(api::static_files))
        .route("/api/info", get(api::info))
        .route("/api/files", get(api::list_files))
        .route("/api/upload", post(api::upload).layer(big_body.clone()))
        .route("/api/upload/chunk", post(chunked::upload_chunk).layer(big_body))
        .route("/api/upload/status", get(chunked::upload_status))
        .route("/api/upload/commit", post(chunked::upload_commit))
        .route("/api/upload/request", post(confirm::upload_request))
        .route("/api/upload/requests", get(confirm::list_requests))
        .route("/api/upload/confirm", post(confirm::confirm))
        .route("/download/{filename}", get(api::download))
        .with_state(AppState {
            dir: Arc::new(download_dir()),
            port,
        })
}

// ---------------------------------------------------------------- 入口

#[tokio::main]
async fn main() {
    let port = match std::env::var("FILE_SHELL_PORT") {
        Ok(v) => v.parse::<u16>().unwrap_or_else(|_| {
            eprintln!("FILE_SHELL_PORT 不是合法端口：{v}");
            std::process::exit(1);
        }),
        Err(_) => pick_port(DEFAULT_PORT).unwrap_or_else(|| {
            eprintln!("在 {DEFAULT_PORT}~{} 范围内找不到可用端口", DEFAULT_PORT + 30);
            std::process::exit(1);
        }),
    };
    print_banner(port);

    let app = build_router(port);
    let addr = std::net::SocketAddr::from(([0, 0, 0, 0], port));
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .unwrap_or_else(|e| {
            eprintln!("绑定 {addr} 失败：{e}");
            std::process::exit(1);
        });
    println!("服务监听：{addr}");

    // axum::serve 需要服务状态可 Clone；State 已 Clone。
    axum::serve(listener, app).await.ok();
}

/// 给测试用：状态里塞进任意目录。
#[allow(dead_code)]
fn build_router_with_dir(dir: PathBuf) -> Router {
    let big_body = axum::extract::DefaultBodyLimit::max(16 * 1024 * 1024);
    Router::new()
        .route("/", get(api::index))
        .route("/static/{path}", get(api::static_files))
        .route("/api/info", get(api::info))
        .route("/api/files", get(api::list_files))
        .route("/api/upload", post(api::upload).layer(big_body.clone()))
        .route("/api/upload/chunk", post(chunked::upload_chunk).layer(big_body))
        .route("/api/upload/status", get(chunked::upload_status))
        .route("/api/upload/commit", post(chunked::upload_commit))
        .route("/api/upload/request", post(confirm::upload_request))
        .route("/api/upload/requests", get(confirm::list_requests))
        .route("/api/upload/confirm", post(confirm::confirm))
        .route("/download/{filename}", get(api::download))
        .with_state(AppState { dir: Arc::new(dir), port: 8765 })
}

// ---------------------------------------------------------------- 类型复用

/// 服务端统一错误：转成 axum 的 (StatusCode, Json) 响应。
pub fn api_error(status: StatusCode, detail: &str) -> Response {
    let body = serde_json::json!({ "detail": detail });
    (status, Json(body)).into_response()
}

/// 手工设置响应头（Range 的 Content-Range、Accept-Ranges 等）。
pub fn headers(entries: Vec<(&'static str, String)>) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (k, v) in entries {
        if let (Ok(name), Ok(value)) = (HeaderName::from_bytes(k.as_bytes()), HeaderValue::from_str(&v)) {
            map.insert(name, value);
        }
    }
    map
}
