//! chunked.rs — 分片上传（大文件断点续传通道）
//!
//! 与 Python 版逐接口对齐：
//!   POST /api/upload/chunk   收一个分片，原样落盘到 .uploads/<session>/pNNNN.part
//!   GET  /api/upload/status  查已收到哪些分片（续传依据）
//!   POST /api/upload/commit  全到齐后校验并流式拼接
//!
//! 为什么分块存而不是直接写目标文件的对应偏移？
//!   直接 seek+write 也能做，但"文件存在但没传完"和"传完了"无法区分，
//!   崩溃/断电后没法判断能不能续。分片独立落盘后：
//!     - 续传 = 列出已存在的 pNNNN，缺哪个补哪个，一目了然
//!     - 每个分片写入原子，不会出现半截数据
//!     - commit 时才拼接，downloads 里永远只有完整文件

use std::collections::BTreeSet;
use std::path::PathBuf;

use axum::{
    extract::{Multipart, Query, State},
    http::StatusCode,
    response::Response,
    Json,
};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};

use crate::filenames::{safe_name, unique_path};
use crate::{api_error, AppState, CHUNK, CHUNK_SIZE};

/// 分片落盘根目录：运行时目录下 .uploads
fn uploads_dir() -> PathBuf {
    crate::runtime_dir().join(".uploads")
}

/// session 只允许 UUID 风格字符（十六进制 + 连字符），防止拿它做路径穿越。
/// 浏览器 crypto.randomUUID() 生成的形如 '3f8a...-....'，长度 36。
fn session_dir(session: &str) -> Result<PathBuf, Response> {
    if session.is_empty()
        || session.len() > 64
        || !session.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
    {
        return Err(api_error(StatusCode::BAD_REQUEST, "非法的会话标识"));
    }
    Ok(uploads_dir().join(session))
}

/// 不校验的会话目录（confirm.rs 模块内部使用，调用方已自行保证 id 合法）。
pub fn session_dir_unchecked(session: &str) -> PathBuf {
    uploads_dir().join(session)
}

#[derive(Serialize, Deserialize)]
pub struct Meta {
    pub filename: String,
    pub size: u64,
    pub total: u32,
    /// pending（报备中）/ approved（接收方已确认）/ committed（已拼接）
    pub status: String,
    /// 关联的报备请求 id（confirm 机制）
    pub request: Option<String>,
    /// 文件夹传输的相对路径（"vacation/photo.jpg"；单文件为 None）
    #[serde(default)]
    pub path: Option<String>,
    /// T1.4: session owner (client IP or x-fs-client header) -- verified on status/commit
    #[serde(default)]
    pub owner: Option<String>,
    /// R1: SHA-256 of the full file (from chunk form field or manifest fallback)
    #[serde(default)]
    pub sha256: Option<String>,
}

// ---------------------------------------------------------------- 收分片

/// 接收一个分片。
///
/// 客户端按 CHUNK_SIZE 切好块，每个分片带元数据一起发过来。
/// 服务端只负责把分片原样落盘，不做任何拼接 —— 中途任何时刻崩溃都不脏数据。
pub async fn upload_chunk(
    State(_state): State<AppState>,
    headers: axum::http::HeaderMap,
    mut multipart: Multipart,
) -> Result<Json<serde_json::Value>, Response> {
    // 先收集文本字段（session/filename/size/index/total），chunk 字段单独流式落盘
    let mut session: Option<String> = None;
    let mut filename: Option<String> = None;
    let mut size: Option<u64> = None;
    let mut index: Option<u32> = None;
    let mut total: Option<u32> = None;
    let mut request_id: Option<String> = None;
    let mut path: Option<String> = None;
    // R1: sha256 of the full file (from chunk form; falls back to manifest)
    let mut sha256: Option<String> = None;

    loop {
        let field = match multipart
            .next_field()
            .await
            .map_err(|e| api_error(StatusCode::BAD_REQUEST, &format!("解析表单失败：{e}")))?
        {
            Some(f) => f,
            None => break,
        };
        let name = field.name().unwrap_or_default().to_string();
        match name.as_str() {
            "session" => {
                session = Some(field.text().await.map_err(|e| {
                    api_error(StatusCode::BAD_REQUEST, &format!("读取 session 失败：{e}"))
                })?)
            }
            "filename" => {
                filename = Some(field.text().await.map_err(|e| {
                    api_error(StatusCode::BAD_REQUEST, &format!("读取 filename 失败：{e}"))
                })?)
            }
            "size" => {
                let t = field.text().await.map_err(|e| {
                    api_error(StatusCode::BAD_REQUEST, &format!("读取 size 失败：{e}"))
                })?;
                size = Some(
                    t.trim()
                        .parse::<u64>()
                        .map_err(|_| api_error(StatusCode::BAD_REQUEST, "size 不合法"))?,
                );
            }
            "index" => {
                let t = field.text().await.map_err(|e| {
                    api_error(StatusCode::BAD_REQUEST, &format!("读取 index 失败：{e}"))
                })?;
                index = Some(
                    t.trim()
                        .parse::<u32>()
                        .map_err(|_| api_error(StatusCode::BAD_REQUEST, "index 不合法"))?,
                );
            }
            "total" => {
                let t = field.text().await.map_err(|e| {
                    api_error(StatusCode::BAD_REQUEST, &format!("读取 total 失败：{e}"))
                })?;
                total = Some(
                    t.trim()
                        .parse::<u32>()
                        .map_err(|_| api_error(StatusCode::BAD_REQUEST, "total 不合法"))?,
                );
            }
            "request" => {
                request_id = Some(field.text().await.map_err(|e| {
                    api_error(StatusCode::BAD_REQUEST, &format!("读取 request 失败：{e}"))
                })?);
            }
            "path" => {
                path = Some(field.text().await.map_err(|e| {
                    api_error(StatusCode::BAD_REQUEST, &format!("读取 path 失败：{e}"))
                })?);
            }
            // R1: full-file SHA-256 (written into meta at session creation)
            "sha256" => {
                sha256 = Some(field.text().await.map_err(|e| {
                    api_error(StatusCode::BAD_REQUEST, &format!("读取 sha256 失败：{e}"))
                })?);
            }
            "chunk" => {
                let session = session.ok_or_else(|| {
                    api_error(StatusCode::BAD_REQUEST, "chunk 之前必须先给 session")
                })?;
                let filename = filename.ok_or_else(|| {
                    api_error(StatusCode::BAD_REQUEST, "chunk 之前必须先给 filename")
                })?;
                let size = size
                    .ok_or_else(|| api_error(StatusCode::BAD_REQUEST, "chunk 之前必须先给 size"))?;
                let index = index.ok_or_else(|| {
                    api_error(StatusCode::BAD_REQUEST, "chunk 之前必须先给 index")
                })?;
                let total = total.ok_or_else(|| {
                    api_error(StatusCode::BAD_REQUEST, "chunk 之前必须先给 total")
                })?;
                // T2.4: require request_id -- chunk upload must have a prior request
                let request_id = request_id.ok_or_else(|| {
                    api_error(
                        StatusCode::BAD_REQUEST,
                        "chunk 之前必须先给 request（报备）",
                    )
                })?;
                let path = path.as_deref();
                // T1.4: owner from x-fs-client header or "unknown"
                let owner = headers
                    .get("x-fs-client")
                    .and_then(|v| v.to_str().ok())
                    .map(|s| s.to_string());
                return save_part(
                    &session,
                    &filename,
                    size,
                    index,
                    total,
                    Some(&request_id),
                    path,
                    owner.as_deref(),
                    sha256.as_deref(),
                    field,
                )
                .await;
            }
            _ => {
                // 未知字段：读掉并忽略（浏览器可能附加别的表单字段）
                let _ = field.text().await;
            }
        }
    }
    Err(api_error(StatusCode::BAD_REQUEST, "缺少 chunk 字段"))
}

/// 把一个分片字段落盘（元数据已解析好）。
// C15: 9 args > clippy's 7-arg limit. Each field maps 1:1 to a multipart form field
// (session/filename/size/index/total/request/path/owner/chunk) -- splitting would
// obscure which form field each parameter serves. Kept explicit on purpose.
#[allow(clippy::too_many_arguments)]
async fn save_part(
    session: &str,
    filename: &str,
    size: u64,
    index: u32,
    total: u32,
    request_id: Option<&str>,
    path: Option<&str>,
    owner: Option<&str>,
    sha256: Option<&str>,
    mut field: axum::extract::multipart::Field<'_>,
) -> Result<Json<serde_json::Value>, Response> {
    if size == 0 || total == 0 || index >= total {
        return Err(api_error(StatusCode::BAD_REQUEST, "分片参数不合法"));
    }
    // T1.5: quota -- max 4096 chunks, max 8GB total
    if total > 4096 {
        return Err(api_error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "分片数超过上限（4096）",
        ));
    }
    if size > 8 * 1024 * 1024 * 1024 {
        return Err(api_error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "文件大小超过上限（8GB）",
        ));
    }

    // R2: concurrent session limit (max 4 active sessions) -- _pending excluded
    let uploads_root = uploads_dir();
    if let Ok(entries) = std::fs::read_dir(&uploads_root) {
        let mut active: usize = 0;
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            // R2.1: manifest staging dirs (_pending) are not sessions
            if name.starts_with('_') {
                continue;
            }
            if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                active += 1;
            }
        }
        if active >= 4 {
            return Err(api_error(
                StatusCode::TOO_MANY_REQUESTS,
                &format!(
                    "并发会话过多（当前 {} 个，上限 4），未完成会话会在 2 小时内自动清理",
                    active
                ),
            ));
        }
    }
    // 期望的分片大小：除了最后一片，其余都是 CHUNK_SIZE
    let expected = std::cmp::min(
        CHUNK_SIZE as u64,
        size.saturating_sub(index as u64 * CHUNK_SIZE as u64),
    );

    let sdir = session_dir(session)?;
    std::fs::create_dir_all(&sdir).map_err(|e| {
        crate::logger::log_error("chunked::save_part", &format!("创建会话目录失败：{e}"));
        api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("创建会话目录失败：{e}"),
        )
    })?;

    // 会话元数据写进 meta.json，断点续传时客户端靠 status 接口就能知道还缺哪些片
    let meta_path = sdir.join("meta.json");
    if !meta_path.exists() {
        // N8: fail-closed -- new sessions MUST have owner (x-fs-client header)
        let owner = owner.map(|s| s.to_string());
        if owner.is_none() {
            return Err(api_error(
                StatusCode::BAD_REQUEST,
                "新会话必须带 x-fs-client 头（会话归属）",
            ));
        }
        let meta = Meta {
            filename: filename.to_string(),
            size,
            total,
            status: "pending".to_string(),
            request: request_id.map(|s| s.to_string()),
            path: path.map(|s| s.to_string()),
            owner: owner.map(|s| s.to_string()),
            sha256: sha256.map(|s| s.to_string()),
        };
        std::fs::write(&meta_path, serde_json::to_string_pretty(&meta).unwrap()).map_err(|e| {
            crate::logger::log_error("chunked::save_part", &format!("写元数据失败：{e}"));
            api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!("写元数据失败：{e}"),
            )
        })?;
        // 把这个会话挂到报备清单下（confirm 机制：commit 前需接收方确认）
        if let Some(rid) = request_id {
            crate::confirm::attach_session(rid, session)?;
        }
    }

    let part = sdir.join(format!("p{:04}.part", index));

    // 流式落盘：先收进缓冲再写（分片本身 ≤2MB，内存占用有上界）
    let mut buf = Vec::with_capacity(expected as usize);
    while let Some(chunk) = field.next().await {
        let chunk = chunk.map_err(|e| {
            api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!("读取分片失败：{e}"),
            )
        })?;
        buf.extend_from_slice(&chunk);
    }
    if buf.len() as u64 != expected {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            &format!(
                "分片 {} 大小不符：期望 {} 字节，实际 {} 字节",
                index,
                expected,
                buf.len()
            ),
        ));
    }
    std::fs::write(&part, &buf).map_err(|e| {
        crate::logger::log_error("chunked::save_part", &format!("写分片失败：{e}"));
        api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("写分片失败：{e}"),
        )
    })?;
    Ok(Json(serde_json::json!({ "ok": true, "index": index })))
}

// ---------------------------------------------------------------- 查状态

#[derive(Deserialize)]
pub struct StatusQuery {
    session: String,
    /// T1.4: owner verification (must match meta.owner)
    #[serde(default)]
    client: Option<String>,
}

#[derive(Serialize)]
pub struct StatusResp {
    session: String,
    filename: String,
    size: u64,
    total: u32,
    received: Vec<u32>,
    complete: bool,
}

/// 查询会话进度：已收到哪些分片。T1.4: verify owner.
pub async fn upload_status(
    State(_state): State<AppState>,
    Query(q): Query<StatusQuery>,
) -> Result<Json<StatusResp>, Response> {
    let sdir = session_dir(&q.session)?;
    if !sdir.is_dir() {
        return Err(api_error(StatusCode::NOT_FOUND, "会话不存在或已结束"));
    }
    let meta: Meta = serde_json::from_slice(
        &std::fs::read(sdir.join("meta.json"))
            .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "会话元数据损坏"))?,
    )
    .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "会话元数据损坏"))?;

    // T1.4: owner verification -- different owner gets 404 (not 403, to not leak existence)
    if let Some(owner) = &meta.owner {
        if owner != q.client.as_deref().unwrap_or("") {
            return Err(api_error(StatusCode::NOT_FOUND, "会话不存在或已结束"));
        }
    }

    // 已收到的分片（p0000/p0001…），排序输出
    let mut received = BTreeSet::new();
    if let Ok(entries) = std::fs::read_dir(&sdir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(num_str) = name.strip_prefix('p').and_then(|s| s.strip_suffix(".part")) {
                if let Ok(num) = num_str.parse::<u32>() {
                    received.insert(num);
                }
            }
        }
    }

    let complete = received.len() as u32 == meta.total
        && (0..meta.total).all(|i| sdir.join(format!("p{i:04}.part")).is_file());
    Ok(Json(StatusResp {
        session: q.session,
        filename: meta.filename,
        size: meta.size,
        total: meta.total,
        received: received.into_iter().collect(),
        complete,
    }))
}

// ---------------------------------------------------------------- 拼接

#[derive(Serialize)]
pub struct CommitResp {
    ok: bool,
    name: String,
    size_text: String,
}

/// commit 走 multipart 表单（字段都是文本，没有文件附件）。
pub async fn upload_commit(
    State(_state): State<AppState>,
    headers: axum::http::HeaderMap,
    multipart: Multipart,
) -> Result<Json<CommitResp>, Response> {
    let form = parse_commit_form(multipart).await?;
    let CommitForm {
        session,
        size,
        total,
        sha256,
    } = form;

    let sdir = session_dir(&session)?;
    if !sdir.is_dir() {
        return Err(api_error(StatusCode::NOT_FOUND, "会话不存在或已结束"));
    }
    let meta: Meta = serde_json::from_slice(
        &std::fs::read(sdir.join("meta.json"))
            .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "会话元数据损坏"))?,
    )
    .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "会话元数据损坏"))?;

    // T1.4: owner verification
    if let Some(owner) = &meta.owner {
        let client = headers
            .get("x-fs-client")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if owner != client {
            return Err(api_error(StatusCode::NOT_FOUND, "会话不存在或已结束"));
        }
    }
    if meta.size != size || meta.total != total {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "会话元数据与提交参数不一致",
        ));
    }

    // T2.2: confirm gate -- request_id is MANDATORY (not optional)
    let request_id = meta.request.as_ref().ok_or_else(|| {
        api_error(
            StatusCode::BAD_REQUEST,
            "分片会话必须关联报备请求（request_id）",
        )
    })?;
    crate::confirm::check_request_status(request_id)?;

    // R1: thin shell -- assembly extracted into assemble_session (card R1.1/R1.2)
    // R1: form sha256 overrides meta value if provided
    if let Some(override_sha) = &sha256 {
        let meta_path = sdir.join("meta.json");
        if let Ok(text) = std::fs::read_to_string(&meta_path) {
            if let Ok(mut m) = serde_json::from_str::<serde_json::Value>(&text) {
                m["sha256"] = serde_json::json!(override_sha);
                let _ = std::fs::write(&meta_path, m.to_string());
            }
        }
    }
    let assembled = assemble_session(&session)?;
    Ok(Json(CommitResp {
        ok: true,
        name: assembled.name,
        size_text: crate::api::human_size(assembled.size),
    }))
}

/// R1: assembled result of a chunk session
pub struct Assembled {
    pub name: String,
    pub path: std::path::PathBuf,
    pub size: u64,
}

/// R1: assemble a chunk session (card R1.1 -- logic unchanged from former inline body):
/// integrity check -> stream concat -> land -> SHA-256 verify -> cleanup + detach.
/// SHA source: meta.sha256 (written at session creation from upload_chunk's sha256 form
/// field); upload_commit's form field overrides it; absent -> manifest fallback.
pub fn assemble_session(session: &str) -> Result<Assembled, Response> {
    let sdir = session_dir(session)?;
    if !sdir.is_dir() {
        return Err(api_error(StatusCode::NOT_FOUND, "会话不存在或已结束"));
    }
    let meta: Meta = serde_json::from_slice(
        &std::fs::read(sdir.join("meta.json"))
            .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "会话元数据损坏"))?,
    )
    .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "会话元数据损坏"))?;

    // SHA source: meta.sha256; if absent, fall back to manifest entry (R1)
    let mut expected_sha: Option<String> = meta.sha256.clone();
    if expected_sha.is_none() {
        if let Some(rid) = &meta.request {
            if let Some(sha) = crate::confirm::lookup_manifest_sha(rid, &meta.filename) {
                expected_sha = Some(sha);
            }
        }
    }
    // T02: manifest 与 meta 都拿不到 sha → 拒绝整单（旧行为是跳过校验直接落地）
    let expected_sha: String = match expected_sha {
        Some(s) => s,
        None => {
            return Err(crate::api_error_code(
                StatusCode::BAD_REQUEST,
                "SHA-256 必填",
                "sha_required",
            ))
        }
    };
    let total = meta.total;
    let size = meta.size;
    for i in 0..total {
        let part = sdir.join(format!("p{i:04}.part"));
        let expected = std::cmp::min(
            CHUNK_SIZE as u64,
            size.saturating_sub(i as u64 * CHUNK_SIZE as u64),
        );
        let Ok(meta_part) = std::fs::metadata(&part) else {
            return Err(api_error(
                StatusCode::BAD_REQUEST,
                &format!("分片 {} 缺失", i),
            ));
        };
        if meta_part.len() != expected {
            return Err(api_error(
                StatusCode::BAD_REQUEST,
                &format!("分片 {} 大小不符", i),
            ));
        }
    }

    // 流式拼接：1MB 缓冲边读边写
    let target = match &meta.path {
        Some(p) if p.contains('/') => crate::filenames::land_path(&crate::download_dir(), p),
        _ => unique_path(&crate::download_dir(), &safe_name(&meta.filename)),
    };
    let mut out = std::fs::File::create(&target).map_err(|e| {
        crate::logger::log_error(
            "chunked::assemble_session",
            &format!("创建目标文件失败：{e}"),
        );
        api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("创建目标文件失败：{e}"),
        )
    })?;
    use std::io::{Read, Write};
    let mut buf = vec![0u8; CHUNK];
    for i in 0..total {
        let mut part = std::fs::File::open(sdir.join(format!("p{i:04}.part"))).map_err(|e| {
            crate::logger::log_error(
                "chunked::assemble_session",
                &format!("打开分片 {} 失败：{e}", i),
            );
            api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!("打开分片 {} 失败：{e}", i),
            )
        })?;
        loop {
            let read = part.read(&mut buf).map_err(|e| {
                crate::logger::log_error(
                    "chunked::assemble_session",
                    &format!("读分片 {} 失败：{e}", i),
                );
                api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    &format!("读分片 {} 失败：{e}", i),
                )
            })?;
            if read == 0 {
                break;
            }
            out.write_all(&buf[..read]).map_err(|e| {
                crate::logger::log_error(
                    "chunked::assemble_session",
                    &format!("写目标文件失败：{e}"),
                );
                api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    &format!("写目标文件失败：{e}"),
                )
            })?;
        }
    }
    drop(out);

    // SHA-256 verification after assembly (R1: same behavior as before)
    // T02: 到这里 expected_sha 一定是 String，校验无条件执行
    {
        let expected_sha = &expected_sha;
        let actual = {
            use sha2::{Digest, Sha256};
            let mut hasher = Sha256::new();
            let mut f = std::fs::File::open(&target).map_err(|e| {
                api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    &format!("打开目标文件失败：{e}"),
                )
            })?;
            let mut buf = vec![0u8; CHUNK];
            loop {
                let read = std::io::Read::read(&mut f, &mut buf).map_err(|e| {
                    api_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        &format!("读目标文件失败：{e}"),
                    )
                })?;
                if read == 0 {
                    break;
                }
                hasher.update(&buf[..read]);
            }
            hasher.finalize().to_vec()
        };
        let actual_hex: String = actual.iter().map(|b| format!("{:02x}", b)).collect();
        if actual_hex != *expected_sha {
            let _ = std::fs::remove_file(&target);
            return Err(api_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                &format!(
                    "SHA-256 校验失败 (expected: {}…, actual: {}…)",
                    &expected_sha[..8.min(expected_sha.len())],
                    &actual_hex[..8.min(actual_hex.len())]
                ),
            ));
        }
    }

    // 拼接完成，清掉会话目录；detach from manifest
    let _ = std::fs::remove_dir_all(&sdir);
    if let Some(request_id) = &meta.request {
        crate::confirm::detach_session(request_id, session);
    }

    let saved_size = std::fs::metadata(&target).map(|m| m.len()).unwrap_or(0);
    let display_name = match &meta.path {
        Some(p) if p.contains('/') => p.clone(),
        _ => meta.filename.clone(),
    };
    Ok(Assembled {
        name: display_name,
        path: target,
        size: saved_size,
    })
}
/// 解析 commit 的表单字段：session/size/total 必填，sha256 可选。
/// 注意：filename 不再接收——拼接口径以会话 meta.json 为准（R1）。
async fn parse_commit_form(mut multipart: Multipart) -> Result<CommitForm, Response> {
    let mut session = None;
    let mut size = None;
    let mut total = None;
    let mut sha256 = None;
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| api_error(StatusCode::BAD_REQUEST, &format!("解析表单失败：{e}")))?
    {
        let name = field.name().unwrap_or_default().to_string();
        let text = field
            .text()
            .await
            .map_err(|e| api_error(StatusCode::BAD_REQUEST, &format!("读取 {} 失败：{e}", name)))?;
        match name.as_str() {
            "session" => session = Some(text),
            "size" => {
                size = Some(
                    text.trim()
                        .parse::<u64>()
                        .map_err(|_| api_error(StatusCode::BAD_REQUEST, "size 不合法"))?,
                );
            }
            "total" => {
                total = Some(
                    text.trim()
                        .parse::<u32>()
                        .map_err(|_| api_error(StatusCode::BAD_REQUEST, "total 不合法"))?,
                );
            }
            "sha256" => sha256 = Some(text),
            _ => {}
        }
    }
    Ok(CommitForm {
        session: session.ok_or_else(|| api_error(StatusCode::BAD_REQUEST, "缺少 session"))?,
        size: size.ok_or_else(|| api_error(StatusCode::BAD_REQUEST, "缺少 size"))?,
        total: total.ok_or_else(|| api_error(StatusCode::BAD_REQUEST, "缺少 total"))?,
        sha256,
    })
}

#[derive(Deserialize)]
struct CommitForm {
    session: String,
    size: u64,
    total: u32,
    /// T2.1: SHA-256 of the full file (for post-assembly verification)
    sha256: Option<String>,
}

// ---------------------------------------------------------------- 下载流

/// 按块吐文件的指定区间（Range 下载用）。
pub fn file_range_reader(
    path: PathBuf,
    start: u64,
    end: u64,
) -> impl futures_util::Stream<Item = Result<axum::body::Bytes, std::io::Error>> + Send + 'static {
    async_stream_blocking_read(path, start, end)
}

/// 整文件按块流式读（完整下载用，不整体载入内存）。
pub fn file_stream_reader(
    path: PathBuf,
) -> impl futures_util::Stream<Item = Result<axum::body::Bytes, std::io::Error>> + Send + 'static {
    async_stream_blocking_read(path, 0, u64::MAX)
}

/// 统一的"阻塞式文件分块读取"流。
///
/// 为什么用 spawn_blocking：文件 IO 是阻塞操作，直接在 tokio 运行时里做
/// 会占住 worker 线程。读取循环整体丢到阻塞线程池，每个 chunk 通过
/// channel 传回 async 侧，内存占用 = 1MB 缓冲 × 4 个在途 chunk。
fn async_stream_blocking_read(
    path: PathBuf,
    start: u64,
    end: u64,
) -> impl futures_util::Stream<Item = Result<axum::body::Bytes, std::io::Error>> + Send + 'static {
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<axum::body::Bytes, std::io::Error>>(4);
    tokio::task::spawn_blocking(move || {
        use std::io::{Read, Seek, SeekFrom};
        let mut file = match std::fs::File::open(&path) {
            Ok(f) => f,
            Err(e) => {
                let _ = tx.blocking_send(Err(e));
                return;
            }
        };
        if let Err(e) = file.seek(SeekFrom::Start(start)) {
            let _ = tx.blocking_send(Err(e));
            return;
        }
        // 注意 end 可能是 u64::MAX（整文件流），end - start + 1 会溢出，
        // 直接用 remaining 的饱和语义：end == MAX 时表示"读到文件尾"
        let mut remaining = if end == u64::MAX {
            usize::MAX
        } else {
            (end - start + 1) as usize
        };
        let mut buf = vec![0u8; CHUNK];
        while remaining > 0 {
            let to_read = std::cmp::min(buf.len(), remaining);
            let read = match file.read(&mut buf[..to_read]) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) => {
                    let _ = tx.blocking_send(Err(e));
                    return;
                }
            };
            remaining -= read;
            let _ = tx.blocking_send(Ok(axum::body::Bytes::copy_from_slice(&buf[..read])));
        }
        drop(tx); // tx 关闭，stream 结束
    });
    tokio_stream::wrappers::ReceiverStream::new(rx)
}
