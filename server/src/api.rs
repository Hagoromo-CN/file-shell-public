//! api.rs -- page + info API + single-file upload/download

use std::collections::HashMap;
use std::sync::OnceLock;

use axum::{
    body::Body,
    extract::{Multipart, Path as UrlPath, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use futures_util::StreamExt;
use serde::Serialize;

use crate::filenames::{resolve_inside, safe_name};
use crate::netinfo;
use crate::{api_error, headers, AppState};

// Static files: embedded at compile time via include_dir!.
// Auto-discovers all files in static/ -- no manual filename updates needed.
use include_dir::include_dir;
static STATIC_DIR: include_dir::Dir = include_dir!("static");

static FILE_MAP: OnceLock<HashMap<String, &'static [u8]>> = OnceLock::new();

fn file_map() -> &'static HashMap<String, &'static [u8]> {
    FILE_MAP.get_or_init(|| {
        let mut m = HashMap::new();
        for f in STATIC_DIR.files() {
            m.insert(f.path().to_string_lossy().into_owned(), f.contents());
        }
        m
    })
}

// ---------------------------------------------------------------- page

/// Homepage: serve embedded index.html.
pub async fn index(State(_state): State<AppState>) -> Response {
    let bytes = file_map()
        .get("index.html")
        .copied()
        .unwrap_or(b"<!DOCTYPE html><html><body>Loading...</body></html>");
    let text = String::from_utf8_lossy(bytes).into_owned();
    let mut headers = axum::http::HeaderMap::new();
    headers.insert(
        axum::http::header::CONTENT_TYPE,
        axum::http::HeaderValue::from_static("text/html; charset=utf-8"),
    );
    (axum::http::StatusCode::OK, headers, text).into_response()
}

/// Serve css/js static resources. Must use embedded, not CDN.
pub async fn static_files(
    State(_state): State<AppState>,
    UrlPath(path): UrlPath<String>,
) -> Response {
    let clean = path.replace('\\', "/");
    if clean.is_empty() || clean.contains("..") || clean.contains('\0') {
        return api_error(StatusCode::BAD_REQUEST, "invalid path").into_response();
    }
    let mut media = mime_guess::from_path(&clean)
        .first_or_octet_stream()
        .essence_str()
        .to_string();
    if media == "text/css" || media == "text/javascript" || media == "text/html" {
        media = format!("{media}; charset=utf-8");
    }
    match file_map().get(&clean) {
        Some(bytes) => {
            let mut hdrs = headers(vec![("Content-Type", media.clone())]);
            hdrs.insert(
                header::CONTENT_LENGTH,
                HeaderValue::from_str(&bytes.len().to_string()).unwrap(),
            );
            (StatusCode::OK, hdrs, Body::from(*bytes)).into_response()
        }
        None => api_error(StatusCode::NOT_FOUND, "resource not found").into_response(),
    }
}

// ---------------------------------------------------------------- info API

#[derive(Serialize)]
pub struct InfoResp {
    hostname: String,
    port: u16,
    ips: Vec<String>,
    urls: Vec<String>,
    download_dir: String,
    /// T06: "local" | "external" —— 前端据此判定"外部页面"（不再靠 baseUrl 猜）
    mode: String,
}

/// Tell frontend: hostname, addresses, download dir.
pub async fn info(State(state): State<AppState>) -> Response {
    // T06: external 页面不需要主机名/网卡/落盘路径 —— 脱敏后只留 mode 与 port
    if state.external {
        return Json(serde_json::json!({ "mode": "external", "port": state.port })).into_response();
    }
    let ips = netinfo::get_local_ips();
    // 外部设备用 External HTTP（端口+1），本地 WebView 用 HTTP（同端口）
    let ext_port = state.port.wrapping_add(1);
    let urls = ips
        .iter()
        .map(|ip| format!("http://{ip}:{ext_port}"))
        .collect();
    Json(InfoResp {
        hostname: netinfo::get_hostname(),
        port: state.port,
        ips,
        urls,
        download_dir: crate::download_dir().display().to_string(),
        mode: "local".to_string(),
    })
    .into_response()
}

// ---------------------------------------------------------------- file list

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

/// List received files (newest first).
pub async fn list_files(State(_state): State<AppState>) -> Result<Json<FilesResp>, Response> {
    let mut items = Vec::new();
    let read = match std::fs::read_dir(crate::download_dir()) {
        Ok(r) => r,
        Err(_) => {
            return Err(api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "read dir failed",
            ))
        }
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
    items.sort_by(|a, b| {
        b.mtime
            .partial_cmp(&a.mtime)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    Ok(Json(FilesResp {
        count: items.len(),
        files: items,
    }))
}

/// Bytes to human-readable.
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

// ---------------------------------------------------------------- single upload

/// Receive file (confirm mechanism: stage first, receiver confirms before landing).
pub async fn upload(mut multipart: Multipart) -> Result<Json<serde_json::Value>, Response> {
    let mut request_id: Option<String> = None;
    // T3.2: stream files to temp files on disk -- no full buffering
    let mut files: Vec<(String, std::path::PathBuf, u64)> = Vec::new();
    // W2: 临时名序号 —— 同一请求里两个同名文件共用临时路径会互相截断
    let mut seq: u32 = 0;
    let mut staged_dir: Option<std::path::PathBuf> = None;

    loop {
        let mut field =
            match multipart.next_field().await.map_err(|e| {
                api_error(StatusCode::BAD_REQUEST, &format!("parse form failed: {e}"))
            })? {
                Some(f) => f,
                None => break,
            };
        let name = field.name().unwrap_or_default().to_string();
        if name == "request" {
            request_id = Some(field.text().await.map_err(|e| {
                api_error(
                    StatusCode::BAD_REQUEST,
                    &format!("read request failed: {e}"),
                )
            })?);
            // Create staged_dir lazily once we have request_id
            if staged_dir.is_none() {
                if let Some(ref rid) = request_id {
                    staged_dir = crate::confirm::require_pending_dir(rid).ok();
                }
            }
        } else if name == "files" {
            let filename = match field.file_name() {
                Some(n) => n.to_string(),
                None => continue,
            };
            // T3.2: stream directly to disk -- no full-file buffering
            // Create staged_dir if not yet available (request_id may come after files)
            let sdir = staged_dir.clone().ok_or_else(|| {
                api_error(StatusCode::BAD_REQUEST, "request id must come before files")
            })?;
            seq += 1;
            // W2: 临时名必须每字段唯一 —— 同名文件共用临时路径会互相截断
            let temp_name = format!(".upload-{seq}-{}.tmp", safe_name(&filename));
            let temp_path = sdir.join(&temp_name);
            let mut file = std::fs::File::create(&temp_path).map_err(|e| {
                api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    &format!("create temp failed: {e}"),
                )
            })?;
            let mut written = 0u64;
            while let Some(chunk) = field.next().await {
                let chunk = chunk.map_err(|e| {
                    api_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        &format!("read upload data failed: {e}"),
                    )
                })?;
                std::io::Write::write_all(&mut file, &chunk).map_err(|e| {
                    api_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        &format!("write chunk failed: {e}"),
                    )
                })?;
                written += chunk.len() as u64;
            }
            drop(file);
            files.push((filename, temp_path, written));
        } else {
            let _ = field.text().await;
        }
    }

    let request_id = request_id.ok_or_else(|| {
        api_error(
            StatusCode::BAD_REQUEST,
            "missing request id: call /api/upload/request first",
        )
    })?;

    let staged_dir = crate::confirm::require_pending_dir(&request_id)?;

    // Rename temp files -> final staged names (with dedup)
    let mut staged = Vec::new();
    for (filename, temp_path, _size) in files {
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
        // Rename temp -> final staged name
        std::fs::rename(&temp_path, &target).map_err(|e| {
            api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!("rename staged failed: {e}"),
            )
        })?;
        staged.push(target.file_name().unwrap().to_string_lossy().into_owned());
    }

    Ok(Json(serde_json::json!({
        "ok": true,
        "staged": staged,
        "waiting": true,
        "message": "file received, waiting for confirmation",
    })))
}

// ---------------------------------------------------------------- download (Range)

/// Parse HTTP Range header, e.g. "bytes=0-1023".
pub fn parse_range(header: &str, file_size: u64) -> Option<(u64, u64)> {
    let header = header.trim();
    let rest = header.strip_prefix("bytes=")?;
    let (start_text, end_text) = rest.split_once('-')?;
    let start: Option<u64> = start_text.parse().ok();
    let end: Option<u64> = end_text.parse().ok();

    let (start, end) = if let (Some(s), Some(e)) = (start, end) {
        (s, e)
    } else if let Some(s) = start {
        (s, file_size.saturating_sub(1))
    } else {
        let e = end?;
        let s = file_size.saturating_sub(e.max(1));
        (s, file_size - 1)
    };

    if start > end || start >= file_size {
        return None;
    }
    Some((start, end.min(file_size - 1)))
}

/// Download file, single request: supports the Range header within ONE response stream.
/// T2.2: accepts ?dt=<token> query param. The token is one-time, so a SECOND request
/// (i.e. a cross-request resume) will be rejected -- resume means "restart the download", not
/// "continue with the same token".
/// T01a: PIN 校验专用端点（external 没有 /api/files，前端不能拿它当校验器）。
/// 挂在 pin_gate 后面 —— 能走到这里就说明 PIN 已经通过。
pub async fn auth_check() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "ok": true }))
}

pub async fn download(
    State(_state): State<AppState>,
    UrlPath(filename): UrlPath<String>,
    connect: Option<axum::extract::Extension<axum::extract::ConnectInfo<std::net::SocketAddr>>>,
    headers_req: HeaderMap,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Response {
    // U3.1: 与 /api/* 共用同一套限速，但顺序必须是"先鉴权、后限速" ——
    //       锁定只作用于失败请求，否则一次攻击就能把整台机器锁死。
    let ip = crate::ip_of(connect.map(|axum::extract::Extension(ci)| ci));
    // T2.2: manual auth -- accept PIN (x-pin header), download token (x-download-token header), or ?dt=<token> query
    let pin = crate::SERVER_PIN
        .lock()
        .unwrap()
        .clone()
        .unwrap_or_default();
    let provided_pin = headers_req
        .get("x-pin")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let token = headers_req
        .get("x-download-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    // T2.2: also accept ?dt=<token> query param (for <a href> native download)
    let query_token = params.get("dt").cloned().unwrap_or_default();
    // T2.2 / T8: token is one-time, but consumed only when the payload is actually delivered.
    let effective_token: &str = if token.is_empty() {
        &query_token
    } else {
        token
    };
    let pin_ok = !pin.is_empty() && crate::pin_eq(provided_pin, &pin);
    let token_ok = !pin_ok
        && matches!(crate::peek_download_token(effective_token), Some(bound) if bound == filename);
    if !pin_ok && !token_ok {
        if crate::pin_locked_for(&ip) {
            return api_error(
                StatusCode::TOO_MANY_REQUESTS,
                "PIN 尝试次数过多，请 60 秒后再试",
            );
        }
        // U3.1: 只有"猜 PIN"才计数。token 是 128 bit 随机值，猜不中；
        //        把"过期/作废 token"也算失败，会让用户刷新旧链接 5 次就锁死自己。
        if !provided_pin.is_empty() {
            crate::pin_record_failure_for(&ip);
        }
        return api_error(StatusCode::FORBIDDEN, "PIN 或下载 token 校验失败");
    }
    if pin_ok {
        crate::pin_record_success_for(&ip);
    }
    let clean = safe_name(&filename);
    let target = match resolve_inside(&crate::download_dir(), &clean) {
        Ok(p) => p,
        Err(e) => return api_error(StatusCode::BAD_REQUEST, &e),
    };
    if !target.is_file() {
        return api_error(StatusCode::NOT_FOUND, "file not found");
    }
    // T8/U6: consume the token only here -- wrong filename / missing file must NOT burn it.
    // U6: single-lock check+consume (TOCTOU-safe): a concurrent loser gets false -> 403
    // T05: Range 续传不消费 token —— iOS Safari 会发多个 Range（多段/断线重试），
    //      旧逻辑第二次就 403。整文件 GET 仍然一次性消费（e2e s6 的语义不变）。
    // T04: Range 共享 1.5× 字节预算（file_size * 3 / 2），超预算即作废。
    let file_size = std::fs::metadata(&target).map(|m| m.len()).unwrap_or(0);
    let media = mime_guess::from_path(&target)
        .first_or_octet_stream()
        .essence_str()
        .to_string();

    let has_range = headers_req.contains_key(header::RANGE);
    if token_ok {
        if has_range {
            // T04: Range 分支先记账再出体；parse_range 返回 None（不可满足）时不记账，走 416
            if let Some((start, end)) = headers_req
                .get(header::RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(|r| parse_range(r, file_size))
            {
                if !crate::charge_range_bytes(
                    effective_token,
                    &filename,
                    end - start + 1,
                    file_size,
                ) {
                    return api_error(StatusCode::FORBIDDEN, "下载 token 已失效");
                }
            }
        } else if !crate::consume_if_matches(effective_token, &filename) {
            return api_error(StatusCode::FORBIDDEN, "下载 token 已失效");
        }
    }

    if let Some(range_header) = headers_req.get(header::RANGE).and_then(|v| v.to_str().ok()) {
        if let Some((start, end)) = parse_range(range_header, file_size) {
            let response_headers = headers(vec![
                ("Accept-Ranges", "bytes".to_string()),
                ("Content-Range", format!("bytes {start}-{end}/{file_size}")),
                ("Content-Length", (end - start + 1).to_string()),
                (
                    "Content-Disposition",
                    format!(
                        "attachment; filename=\"{}\"",
                        target.file_name().unwrap().to_string_lossy()
                    ),
                ),
                ("Content-Type", media.clone()),
            ]);
            let body = axum::body::Body::from_stream(crate::chunked::file_range_reader(
                target, start, end,
            ));
            return (StatusCode::PARTIAL_CONTENT, response_headers, body).into_response();
        }
        let mut hdrs = headers(vec![("Content-Range", format!("bytes */{file_size}"))]);
        hdrs.insert(header::CONTENT_LENGTH, HeaderValue::from_static("0"));
        return (
            StatusCode::RANGE_NOT_SATISFIABLE,
            hdrs,
            "range not satisfiable".to_string(),
        )
            .into_response();
    }

    let response_headers = headers(vec![
        ("Accept-Ranges", "bytes".to_string()),
        ("Content-Type", media.clone()),
        (
            "Content-Disposition",
            format!(
                "attachment; filename=\"{}\"",
                target.file_name().unwrap().to_string_lossy()
            ),
        ),
    ]);
    let body = axum::body::Body::from_stream(crate::chunked::file_stream_reader(target));
    (StatusCode::OK, response_headers, body).into_response()
}
