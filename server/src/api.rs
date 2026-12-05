//! api.rs — 页面与信息接口 + 单文件上传/下载
//!
//! 与 Python/FastAPI 版逐接口对齐，行为一致：
//!   GET  /                 页面
//!   GET  /static/{path}    css/js 静态资源
//!   GET  /api/info         本机信息（主机名/端口/地址/存放目录）
//!   GET  /api/files        已收到文件列表
//!   POST /api/upload       单文件上传（小文件快路径，流式落盘）
//!   GET  /download/{name}  下载（支持 Range 断点续传）

use std::path::PathBuf;

use axum::{
    extract::{Multipart, Path as UrlPath, State},
    body::Body,
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use futures_util::StreamExt;
use serde::Serialize;

use crate::filenames::{resolve_inside, safe_name, unique_path};
use crate::netinfo;
use crate::{api_error, headers, AppState};

/// 静态资源目录：编译期固定在 server/static（与 Python 版 STATIC_DIR 等价）。
fn static_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("static")
}

// ---------------------------------------------------------------- 页面

/// 主页：把 static/index.html 交给浏览器。
pub async fn index(State(_state): State<AppState>) -> Response {
    let page = static_dir().join("index.html");
    match std::fs::read_to_string(&page) {
        Ok(text) => text.into_response(),
        Err(_) => api_error(StatusCode::INTERNAL_SERVER_ERROR, "页面文件缺失：server/static/index.html").into_response(),
    }
}

/// 提供 css / js 等静态资源。注意：必须走本地文件，不能用 CDN，
/// 因为热点场景下可能根本没有外网。
pub async fn static_files(
    State(state): State<AppState>,
    UrlPath(path): UrlPath<String>,
) -> Response {
    // 与 resolve_inside 同款防护：只取最后一段，剥掉目录部分
    let clean = path.replace('\\', "/").rsplit('/').next().unwrap_or("").to_string();
    let target = match resolve_inside(&static_dir(), &clean) {
        Ok(p) => p,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "非法路径").into_response(),
    };
    if !target.is_file() {
        return api_error(StatusCode::NOT_FOUND, "资源不存在").into_response();
    }
    let media = mime_guess::from_path(&target).first_or_octet_stream().essence_str().to_string();
    match std::fs::read(&target) {
        Ok(bytes) => {
            let mut hdrs = headers(vec![("Content-Type", media.clone())]);
            hdrs.insert(
                header::CONTENT_LENGTH,
                HeaderValue::from_str(&bytes.len().to_string()).unwrap(),
            );
            (StatusCode::OK, hdrs, Body::from(bytes)).into_response()
        }
        Err(_) => api_error(StatusCode::NOT_FOUND, "资源不存在").into_response(),
    }
}

// ---------------------------------------------------------------- 信息接口

#[derive(Serialize)]
pub struct InfoResp {
    hostname: String,
    port: u16,
    ips: Vec<String>,
    urls: Vec<String>,
    download_dir: String,
}

/// 告诉前端：本机叫什么、有哪些可访问地址、文件存在哪个目录。
pub async fn info(State(state): State<AppState>) -> Json<InfoResp> {
    let ips = netinfo::get_local_ips();
    let urls = ips.iter().map(|ip| format!("http://{ip}:{}", state.port)).collect();
    Json(InfoResp {
        hostname: netinfo::get_hostname(),
        port: state.port,
        ips,
        urls,
        download_dir: state.dir.display().to_string(),
    })
}

// ---------------------------------------------------------------- 文件列表

#[derive(Serialize)]
pub struct FileItem {
    name: String,
    size: u64,
    size_text: String,
    mtime: f64,
}

#[derive(Serialize)]
pub struct FilesResp {
    count: usize,
    files: Vec<FileItem>,
}

/// 列出已收到的文件（按时间倒序）。
pub async fn list_files(State(state): State<AppState>) -> Result<Json<FilesResp>, Response> {
    let mut items = Vec::new();
    let read = match std::fs::read_dir(state.dir.as_ref()) {
        Ok(r) => r,
        Err(_) => return Err(api_error(StatusCode::INTERNAL_SERVER_ERROR, "读取下载目录失败")),
    };
    for entry in read.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(stat) = entry.metadata() else { continue };
        let size = stat.len();
        let mtime = stat
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::SystemTime::UNIX_EPOCH).ok())
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        items.push(FileItem {
            name,
            size,
            size_text: human_size(size),
            mtime,
        });
    }
    // 按时间倒序（最新的在前）
    items.sort_by(|a, b| b.mtime.partial_cmp(&a.mtime).unwrap_or(std::cmp::Ordering::Equal));
    Ok(Json(FilesResp {
        count: items.len(),
        files: items,
    }))
}

/// 字节数转人看得懂的形式。与前端 humanSize 口径一致。
pub fn human_size(num: u64) -> String {
    let mut size = num as f64;
    for unit in ["B", "KB", "MB", "GB", "TB"] {
        if size < 1024.0 || unit == "TB" {
            return if unit == "B" {
                format!("{size:.0} B")
            } else {
                format!("{size:.1} {unit}")
            };
        }
        size /= 1024.0;
    }
    format!("{size:.1} TB")
}

// ---------------------------------------------------------------- 单文件上传

/// 接收文件（小文件快路径）。
///
/// 这里是"流式写入"：从 multipart 流里每次只读 1MB 存到硬盘。
/// 如果一次性收完再落盘，传个 4GB 的视频会把内存吃光。
pub async fn upload(
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> Result<Json<serde_json::Value>, Response> {
    let mut saved = Vec::new();

    loop {
        // 没文件名的字段不是上传文件，跳过
        let mut field = match multipart.next_field().await.map_err(|e| {
            api_error(StatusCode::BAD_REQUEST, &format!("解析表单失败：{e}"))
        })? {
            Some(f) => f,
            None => break,
        };
        let filename = match field.file_name() {
            Some(name) => name.to_string(),
            None => continue,
        };
        let name = safe_name(&filename);
        let target = unique_path(&state.dir, &name);

        // 流式落盘：Field 就是一个字节流，逐块读、逐块写，内存只占 1MB
        let mut file = match std::fs::File::create(&target) {
            Ok(f) => f,
            Err(e) => {
                // 写入失败时清掉半个文件，别留下损坏的残留
                let _ = std::fs::remove_file(&target);
                return Err(api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    &format!("保存 {} 时出错：{e}", target.display()),
                ));
            }
        };
        while let Some(chunk) = field.next().await {
            let chunk = chunk.map_err(|e| {
                let _ = std::fs::remove_file(&target);
                api_error(StatusCode::INTERNAL_SERVER_ERROR, &format!("读取上传数据失败：{e}"))
            })?;
            use std::io::Write;
            if file.write_all(&chunk).is_err() {
                let _ = std::fs::remove_file(&target);
                return Err(api_error(StatusCode::INTERNAL_SERVER_ERROR, "写入失败"));
            }
        }
        let saved_name = target.file_name().unwrap().to_string_lossy().into_owned();
        let saved_size = std::fs::metadata(&target).map(|m| m.len()).unwrap_or(0);
        saved.push(serde_json::json!({
            "name": saved_name,
            "size_text": human_size(saved_size),
        }));
    }

    Ok(Json(serde_json::json!({ "ok": true, "saved": saved })))
}

// ---------------------------------------------------------------- 下载（Range）

/// 解析 HTTP Range 请求头，形如 "bytes=0-1023"。
///
/// 为什么必须支持它：iOS Safari、以及各种视频播放器都会先发 Range 请求
/// 来分段取数据。不支持 Range 的话，iPhone 上下载大文件经常直接失败。
pub fn parse_range(header: &str, file_size: u64) -> Option<(u64, u64)> {
    let header = header.trim();
    let Some(rest) = header.strip_prefix("bytes=") else { return None };
    let Some((start_text, end_text)) = rest.split_once('-') else { return None };
    let start: Option<u64> = start_text.parse().ok();
    let end: Option<u64> = end_text.parse().ok();

    let (start, end) = if let (Some(s), Some(e)) = (start, end) {
        (s, e)
    } else if let Some(s) = start {
        // "bytes=100-" 表示 100 到末尾
        (s, file_size.saturating_sub(1))
    } else if let Some(e) = end {
        // "bytes=-500" 表示"最后 500 字节"
        let s = file_size.saturating_sub(e.max(1));
        (s, file_size - 1)
    } else {
        return None;
    };

    if start > end || start >= file_size {
        return None;
    }
    Some((start, end.min(file_size - 1)))
}

/// 下载文件，支持断点续传所需的 Range 请求。
pub async fn download(
    State(state): State<AppState>,
    UrlPath(filename): UrlPath<String>,
    headers_req: HeaderMap,
) -> Response {
    let clean = safe_name(&filename);
    let target = match resolve_inside(&state.dir, &clean) {
        Ok(p) => p,
        Err(e) => return api_error(StatusCode::BAD_REQUEST, &e),
    };
    if !target.is_file() {
        return api_error(StatusCode::NOT_FOUND, "文件不存在或已被移走");
    }

    let file_size = std::fs::metadata(&target).map(|m| m.len()).unwrap_or(0);
    let media = mime_guess::from_path(&target).first_or_octet_stream().essence_str().to_string();

    // Range 请求
    if let Some(range_header) = headers_req.get(header::RANGE).and_then(|v| v.to_str().ok()) {
        if let Some((start, end)) = parse_range(range_header, file_size) {
            let mut response_headers = headers(vec![
                ("Accept-Ranges", "bytes".to_string()),
                ("Content-Range", format!("bytes {start}-{end}/{file_size}")),
                ("Content-Length", (end - start + 1).to_string()),
                (
                    "Content-Disposition",
                    format!("attachment; filename=\"{}\"", target.file_name().unwrap().to_string_lossy()),
                ),
                ("Content-Type", media.clone()),
            ]);
            // 206 Partial Content：只返回区间里的字节
            let body = axum::body::Body::from_stream(crate::chunked::file_range_reader(target, start, end));
            return (StatusCode::PARTIAL_CONTENT, response_headers, body).into_response();
        }
        // Range 无效时按规范回 416，让客户端改用完整下载
        let mut hdrs = headers(vec![("Content-Range", format!("bytes */{file_size}"))]);
        hdrs.insert(header::CONTENT_LENGTH, HeaderValue::from_static("0"));
        return (
            StatusCode::RANGE_NOT_SATISFIABLE,
            hdrs,
            "文件区间超出范围".to_string(),
        )
            .into_response();
    }

    // 完整下载：分块读，不整体载入内存
    let mut response_headers = headers(vec![
        ("Accept-Ranges", "bytes".to_string()),
        ("Content-Type", media.clone()),
        (
            "Content-Disposition",
            format!("attachment; filename=\"{}\"", target.file_name().unwrap().to_string_lossy()),
        ),
    ]);
    let body = axum::body::Body::from_stream(crate::chunked::file_stream_reader(target));
    (StatusCode::OK, response_headers, body).into_response()
}
