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

use crate::filenames::{resolve_inside, safe_name};
use crate::netinfo;
use crate::{api_error, headers, AppState};

/// 静态资源目录：编译期内嵌（include_dir!）。
/// 不能用磁盘路径 —— CARGO_MANIFEST_DIR 是【编译机】的路径（Windows 上是
/// H:\File_Shell\server），APK 里根本不存在这个路径，页面会 404/报
/// "页面文件缺失"。内嵌后安卓/桌面同一套代码都能取到页面与资源。
use include_dir::include_dir;
static STATIC_DIR: include_dir::Dir = include_dir!("static");

// ---------------------------------------------------------------- 页面

/// 主页：把内嵌的 index.html 交给浏览器。
pub async fn index(State(_state): State<AppState>) -> Response {
    match STATIC_DIR.get_file("index.html") {
        Some(file) => {
            // 关键：必须显式设置 Content-Type 为 text/html。
            // axum 对 String 默认返回 text/plain，浏览器会把 HTML 当纯文本显示。
            let text = String::from_utf8_lossy(file.contents()).into_owned();
            let mut headers = axum::http::HeaderMap::new();
            headers.insert(
                axum::http::header::CONTENT_TYPE,
                axum::http::HeaderValue::from_static("text/html; charset=utf-8"),
            );
            (axum::http::StatusCode::OK, headers, text).into_response()
        }
        None => api_error(StatusCode::INTERNAL_SERVER_ERROR, "页面文件缺失：index.html 未内嵌").into_response(),
    }
}

/// 提供 css / js 等静态资源。注意：必须走内嵌，不能用 CDN，
/// 因为热点场景下可能根本没有外网。
pub async fn static_files(State(_state): State<AppState>, UrlPath(path): UrlPath<String>) -> Response {
    // 与 resolve_inside 同款防护：只取最后一段，剥掉目录部分。
    // 内嵌目录不存在路径穿越问题（get_file 按文件名查），但仍只认
    // 纯文件名（rsplit 后不含分隔符），防御性一致。
    let clean = path.replace('\\', "/").rsplit('/').next().unwrap_or("").to_string();
    if clean.is_empty() || clean.contains('/') || clean == "." || clean == ".." {
        return api_error(StatusCode::BAD_REQUEST, "非法路径").into_response();
    }
    // CSS/JS 必须带 charset=utf-8，否则 WebView2 可能误解码导致样式失效
    let mut media = mime_guess::from_path(&clean).first_or_octet_stream().essence_str().to_string();
    if media == "text/css" || media == "text/javascript" || media == "text/html" {
        media = format!("{media}; charset=utf-8");
    }
    match STATIC_DIR.get_file(&clean) {
        Some(file) => {
            let bytes = file.contents().to_vec();
            let mut hdrs = headers(vec![("Content-Type", media.clone())]);
            hdrs.insert(
                header::CONTENT_LENGTH,
                HeaderValue::from_str(&bytes.len().to_string()).unwrap(),
            );
            (StatusCode::OK, hdrs, Body::from(bytes)).into_response()
        }
        None => api_error(StatusCode::NOT_FOUND, "资源不存在").into_response(),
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
        download_dir: crate::download_dir().display().to_string(),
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
pub async fn list_files(State(_state): State<AppState>) -> Result<Json<FilesResp>, Response> {
    let mut items = Vec::new();
    let read = match std::fs::read_dir(crate::download_dir()) {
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

/// 接收文件（confirm 机制：写入暂存区，接收方确认后才落盘 downloads）。
///
/// 表单字段：request（报备请求 id）+ files（文件）。
/// 没有 request 直接 400 —— 同网段任何人不能把文件直接塞进你的 downloads。
pub async fn upload(mut multipart: Multipart) -> Result<Json<serde_json::Value>, Response> {
    // 先取 request 字段，再收集文件
    let mut request_id: Option<String> = None;
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();

    loop {
        let mut field = match multipart.next_field().await.map_err(|e| {
            api_error(StatusCode::BAD_REQUEST, &format!("解析表单失败：{e}"))
        })? {
            Some(f) => f,
            None => break,
        };
        let name = field.name().unwrap_or_default().to_string();
        if name == "request" {
            request_id = Some(field.text().await.map_err(|e| {
                api_error(StatusCode::BAD_REQUEST, &format!("读取 request 失败：{e}"))
            })?);
        } else if name == "files" {
            let filename = match field.file_name() {
                Some(n) => n.to_string(),
                None => continue,
            };
            let mut buf = Vec::new();
            while let Some(chunk) = field.next().await {
                let chunk = chunk.map_err(|e| {
                    api_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        &format!("读取上传数据失败：{e}"),
                    )
                })?;
                buf.extend_from_slice(&chunk);
            }
            files.push((filename, buf));
        } else {
            // 未知字段：读掉并忽略
            let _ = field.text().await;
        }
    }

    let request_id = request_id.ok_or_else(|| {
        api_error(
            StatusCode::BAD_REQUEST,
            "缺少 request 报备标识：请先调用 /api/upload/request 报备文件",
        )
    })?;

    // 校验报备请求并拿到暂存目录
    let staged_dir = crate::confirm::require_pending_dir(&request_id)?;

    // 逐个文件写入暂存区（暂存区内重名加序号；落盘时的重名处理在 confirm）
    let mut staged = Vec::new();
    for (filename, data) in files {
        let name = safe_name(&filename);
        let mut target = staged_dir.join(&name);
        let mut index = 1u32;
        while target.exists() {
            let (stem, suffix) = match name.rfind('.') {
                Some(pos) if pos > 0 => (&name[..pos], &name[pos..]),
                _ => (&name[..], ""),
            };
            target = staged_dir.join(format!("{}({}){}", stem, index, suffix));
            index += 1;
        }
        std::fs::write(&target, &data).map_err(|e| {
            api_error(StatusCode::INTERNAL_SERVER_ERROR, &format!("写入暂存区失败：{e}"))
        })?;
        staged.push(target.file_name().unwrap().to_string_lossy().into_owned());
    }

    Ok(Json(serde_json::json!({
        "ok": true,
        "staged": staged,
        "waiting": true,
        "message": "文件已接收，等待对方确认",
    })))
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
    State(_state): State<AppState>,
    UrlPath(filename): UrlPath<String>,
    headers_req: HeaderMap,
) -> Response {
    let clean = safe_name(&filename);
    let target = match resolve_inside(&crate::download_dir(), &clean) {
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
