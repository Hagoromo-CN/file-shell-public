//! confirm.rs — 接收方确认机制（"先报备、后落地"）
//!
//! 要解决的安全问题：现在任何同网段的人 POST /api/upload，文件就直接落进
//! 你的 downloads 文件夹 —— 可以被塞垃圾文件。改成：
//!   1. 发送方先 POST /api/upload/request 报备（文件名/大小，不传数据）
//!   2. 服务端页面轮询 GET /api/upload/requests 看到待确认请求
//!   3. 接收方点"接受" → 单发文件从暂存区落盘，分片会话标记"已批准"
//!      （commit 时才拼接）；点"拒绝" → 全部删除
//!   4. 1 小时没人理的请求自动清理（sweep_stale_pending）

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::{
    extract::State,
    http::StatusCode,
    response::Response,
    Json,
};
use serde::{Deserialize, Serialize};

use crate::filenames::{safe_name, unique_path};
use crate::{api_error, AppState};

/// 暂存根目录：运行时目录下 .uploads/_pending
fn pending_root() -> PathBuf {
    crate::runtime_dir().join(".uploads").join("_pending")
}

/// request_id 只允许 UUID 风格字符（十六进制 + 连字符），防路径穿越。
fn pending_dir(id: &str) -> Result<PathBuf, Response> {
    if id.is_empty() || id.len() > 64 || !id.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        return Err(api_error(StatusCode::BAD_REQUEST, "非法的请求标识"));
    }
    Ok(pending_root().join(id))
}

/// 待确认清单（manifest.json 的结构）。
#[derive(Serialize, Deserialize, Clone)]
pub struct Manifest {
    pub id: String,
    /// 单发文件（暂存在 _pending/<id>/ 下）
    pub files: Vec<ManifestFile>,
    /// 关联的分块会话（commit 前需接收方确认）
    pub sessions: Vec<String>,
    pub status: String, // pending / accepted / rejected
    pub created: f64,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct ManifestFile {
    pub name: String,
    pub size: u64,
    /// 发送方计算的 SHA-256（可选；带了就在落盘前复验，坏文件拒收）
    #[serde(default)]
    pub sha256: Option<String>,
    /// 文件夹传输的相对路径（"vacation/photo.jpg"；单文件为 None）
    #[serde(default)]
    pub path: Option<String>,
}

/// 超过这个时限没人确认的请求视为垃圾，整体清理（含暂存文件与会话）。
const PENDING_TTL_SECS: f64 = 3600.0;

// ---------------------------------------------------------------- 报备

#[derive(Deserialize)]
pub struct RequestBody {
    pub files: Vec<ManifestFile>,
}

/// 发送方报备：文件清单先给服务端，暂不传数据。
pub async fn upload_request(State(_state): State<AppState>, Json(body): Json<RequestBody>) -> Result<Json<serde_json::Value>, Response> {
    if body.files.is_empty() {
        return Err(api_error(StatusCode::BAD_REQUEST, "文件清单为空"));
    }
    for f in &body.files {
        if f.name.trim().is_empty() || f.size == 0 {
            return Err(api_error(StatusCode::BAD_REQUEST, "文件名或大小不合法"));
        }
        // T2.1: fail-closed -- reject filenames with path separators or traversal
        if f.name.contains('/') || f.name.contains('\\') || f.name.contains("..") {
            return Err(api_error(StatusCode::BAD_REQUEST, "文件名含非法字符"));
        }
        // 哈希必须是 64 位十六进制（防注入进日志/清单的任意字符）
        if let Some(h) = &f.sha256 {
            if h.len() != 64 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(api_error(StatusCode::BAD_REQUEST, "SHA-256 格式不合法"));
            }
        }
    }

    // request_id：浏览器 crypto.randomUUID 的兜底（同前端 newSessionId）
    let id = simple_request_id();
    let dir = pending_dir(&id)?;
    std::fs::create_dir_all(&dir)
        .map_err(|e| {
            crate::logger::log_error("confirm::upload_request", &format!("创建暂存目录失败：{e}"));
            api_error(StatusCode::INTERNAL_SERVER_ERROR, &format!("创建暂存目录失败：{e}"))
        })?;

    let manifest = Manifest {
        id: id.clone(),
        files: body.files,
        sessions: Vec::new(),
        status: "pending".to_string(),
        created: now_secs(),
    };
    std::fs::write(dir.join("manifest.json"), serde_json::to_string_pretty(&manifest).unwrap())
        .map_err(|e| {
            crate::logger::log_error("confirm::upload_request", &format!("写清单失败：{e}"));
            api_error(StatusCode::INTERNAL_SERVER_ERROR, &format!("写清单失败：{e}"))
        })?;

    Ok(Json(serde_json::json!({ "request_id": id })))
}

/// 简易随机 id（十六进制）。浏览器 crypto.randomUUID 不可用时的兜底：
/// 纳秒时间戳 + 进程 id 拼三段，碰撞概率可忽略。
fn simple_request_id() -> String {
    let t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{:08x}{:08x}{:08x}", t, t >> 32, std::process::id())
}

fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

// ---------------------------------------------------------------- 查询

#[derive(Serialize)]
pub struct PendingView {
    pub id: String,
    pub files: Vec<ManifestFile>,
    pub total_size: u64,
    pub created: f64,
}

/// 接收方页面轮询：列出所有 pending 状态的请求。
pub async fn list_requests(State(_state): State<AppState>) -> Json<serde_json::Value> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(pending_root()) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(path.join("manifest.json")) else {
                continue;
            };
            let Ok(m): Result<Manifest, _> = serde_json::from_str(&text) else {
                continue;
            };
            if m.status == "pending" {
                let total: u64 = m.files.iter().map(|f| f.size).sum();
                out.push(serde_json::json!(PendingView {
                    id: m.id,
                    files: m.files,
                    total_size: total,
                    created: m.created,
                }));
            }
        }
    }
    Json(serde_json::json!({ "requests": out }))
}

// ---------------------------------------------------------------- 确认

#[derive(Deserialize)]
pub struct ConfirmBody {
    pub request_id: String,
    pub accept: bool,
}

/// 接收方确认（接受/拒绝）。
///
/// 接受：单发文件从暂存区落盘到 downloads（重名自动加序号）；
///       分块会话在 manifest 里标记 accepted，commit 接口据此放行。
/// 拒绝：暂存文件与关联会话全部删除。
pub async fn confirm(
    State(state): State<AppState>,
    Json(body): Json<ConfirmBody>,
) -> Result<Json<serde_json::Value>, Response> {
    let dir = pending_dir(&body.request_id)?;
    let text = std::fs::read(dir.join("manifest.json"))
        .map_err(|_| api_error(StatusCode::NOT_FOUND, "请求不存在或已处理"))?;
    let mut m: Manifest = serde_json::from_slice(&text)
        .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "清单损坏"))?;

    if m.status != "pending" {
        return Err(api_error(StatusCode::CONFLICT, "该请求已被处理过"));
    }

    if body.accept {
        // 单发文件落盘（先写暂存后验证：哈希不符就删掉，不进 downloads）
        let mut landed = Vec::new();
        let mut corrupted = Vec::new();
        for f in &m.files {
            // 暂存名与 api.rs upload 对齐：safe_name 处理后的文件名
            // 文件夹传输用扁平化路径（"/" → "__"），单文件用 safe_name(f.name)
            let staged_name = match &f.path {
                Some(p) if p.contains('/') => p.split('/').collect::<Vec<_>>().join("__"),
                _ => crate::filenames::safe_name(&f.name),
            };
            let staged = dir.join(&staged_name);
            if staged.is_file() {
                // SHA-256 复验（发送方带了哈希才验）
                if let Some(expected) = &f.sha256 {
                    if let Ok(data) = std::fs::read(&staged) {
                        let actual = sha256_hex(&data);
                        if actual != *expected {
                            corrupted.push(f.name.clone());
                            let _ = std::fs::remove_file(&staged);
                            continue;
                        }
                    }
                }
                // 有相对路径 → 保留文件夹结构落地；否则平铺
                let target = match &f.path {
                    Some(p) if p.contains('/') => {
                        crate::filenames::land_path(&crate::download_dir(), p)
                    }
                    _ => unique_path(&crate::download_dir(), &safe_name(&f.name)),
                };
                // T4.1: atomic landing -- write temp then rename
                // Prevents partial writes from corrupting the target file
                let temp_target = target.with_extension(format!(
                    "{}.tmp",
                    target.extension().unwrap_or_default().to_string_lossy()
                ));
                if std::fs::rename(&staged, &temp_target).is_ok() {
                    // Atomic rename temp -> final
                    if std::fs::rename(&temp_target, &target).is_ok() {
                        let display = match &f.path {
                            Some(p) if p.contains('/') => p.clone(),
                            _ => f.name.clone(),
                        };
                        landed.push(display);
                    } else {
                        // Rename failed -- clean up temp
                        let _ = std::fs::remove_file(&temp_target);
                    }
                } else {
                    // Cross-drive rename failed -- copy+delete (non-atomic fallback)
                    if std::fs::copy(&staged, &target).is_ok() {
                        let _ = std::fs::remove_file(&staged);
                        landed.push(target.file_name().unwrap().to_string_lossy().into_owned());
                    }
                }
            }
        }
        // 分块会话标记已批准（commit 接口据此放行拼接）
        for sid in &m.sessions {
            let sdir = crate::chunked::session_dir_unchecked(sid);
            if sdir.is_dir() {
                let meta_path = sdir.join("meta.json");
                if let Ok(text) = std::fs::read_to_string(&meta_path) {
                    if let Ok(mut meta) = serde_json::from_str::<crate::chunked::Meta>(&text) {
                        meta.status = "approved".to_string();
                        let _ = std::fs::write(&meta_path, serde_json::to_string_pretty(&meta).unwrap());
                    }
                }
            }
        }
        m.status = "accepted".to_string();
        let _ = std::fs::write(dir.join("manifest.json"), serde_json::to_string_pretty(&m).unwrap());
        // 有文件损坏：单独告知（坏文件已删，剩下的正常落盘）
        if !corrupted.is_empty() {
            return Ok(Json(serde_json::json!({
                "ok": true,
                "accepted": true,
                "landed": landed,
                "corrupted": corrupted,
                "message": format!("{} 个文件哈希校验失败已丢弃：{}",
                    corrupted.len(), corrupted.join("、")),
            })));
        }
        Ok(Json(serde_json::json!({
            "ok": true,
            "accepted": true,
            "landed": landed,
        })))
    } else {
        // 拒绝：暂存 + 关联会话全部删除
        for sid in &m.sessions {
            let _ = std::fs::remove_dir_all(crate::chunked::session_dir_unchecked(sid));
        }
        let _ = std::fs::remove_dir_all(&dir);
        Ok(Json(serde_json::json!({
            "ok": true,
            "accepted": false,
            "rejected": true,
        })))
    }
}

// ---------------------------------------------------------------- 清理

/// 启动时清理：超过 TTL 没人确认的请求，连暂存带会话一起删。
pub fn sweep_stale_pending() {
    let root = pending_root();
    if !root.is_dir() {
        return;
    }
    let now = now_secs();
    if let Ok(entries) = std::fs::read_dir(&root) {
        for entry in entries.flatten() {
            if !entry.path().is_dir() {
                continue;
            }
            let _id = entry.file_name().to_string_lossy().into_owned();
            let dir = entry.path();
            let Ok(text) = std::fs::read_to_string(dir.join("manifest.json")) else {
                continue;
            };
            let Ok(m) : Result<Manifest, _> = serde_json::from_str(&text) else {
                continue;
            };
            if m.status == "pending" && now - m.created > PENDING_TTL_SECS {
                for sid in &m.sessions {
                    let _ = std::fs::remove_dir_all(crate::chunked::session_dir_unchecked(sid));
                }
                let _ = std::fs::remove_dir_all(&dir);
            }
        }
    }
}

/// 校验 request_id 并返回暂存目录（upload 单发接口用）。
pub fn require_pending_dir(request_id: &str) -> Result<PathBuf, Response> {
    let dir = pending_dir(request_id)?;
    if !dir.join("manifest.json").is_file() {
        return Err(api_error(StatusCode::NOT_FOUND, "报备请求不存在，请重新报备"));
    }
    Ok(dir)
}

/// 校验 request_id 并把会话挂到该请求清单下（分块接口用）。
pub fn attach_session(request_id: &str, session: &str) -> Result<(), Response> {
    let dir = pending_dir(request_id)?;
    let text = std::fs::read(dir.join("manifest.json"))
        .map_err(|_| api_error(StatusCode::NOT_FOUND, "报备请求不存在，请重新报备"))?;
    let mut m: Manifest = serde_json::from_slice(&text)
            .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "清单损坏"))?;
    if m.status != "pending" {
        return Err(api_error(StatusCode::CONFLICT, "该请求已被处理，无法继续上传"));
    }
    if !m.sessions.contains(&session.to_string()) {
        m.sessions.push(session.to_string());
        std::fs::write(dir.join("manifest.json"), serde_json::to_string_pretty(&m).unwrap())
            .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "更新清单失败"))?;
    }
    Ok(())
}

/// 查询请求状态（commit 门禁用）：pending → 拒绝；approved → 放行。
pub fn check_request_status(request_id: &str) -> Result<(), Response> {
    let dir = pending_dir(request_id)?;
    let text = std::fs::read(dir.join("manifest.json"))
        .map_err(|_| api_error(StatusCode::NOT_FOUND, "报备请求不存在"))?;
    let m: Manifest = serde_json::from_slice(&text)
        .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "清单损坏"))?;
    match m.status.as_str() {
        "approved" | "accepted" => Ok(()),
        "rejected" => Err(api_error(StatusCode::FORBIDDEN, "接收方已拒绝该请求")),
        _ => Err(api_error(StatusCode::FORBIDDEN, "文件已传完，等待接收方确认后才会保存")),
    }
}

/// SHA-256 十六进制（小写）。用 sha2 crate（RustCrypto 审计实现）。
pub fn sha256_hex(data: &[u8]) -> String {
    use sha2::{Digest as _, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(data);
    let bytes = hasher.finalize();
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// 清单里还挂着这个会话吗（commit 后从清单摘掉）。
pub fn detach_session(request_id: &str, session: &str) {
    // 直接构造路径（pending_dir 已校验 request_id 格式）
    if let Ok(dir) = pending_dir(request_id) {
        let path = dir.join("manifest.json");
        if let Ok(text) = std::fs::read_to_string(&path) {
            if let Ok(mut m) = serde_json::from_str::<Manifest>(&text) {
                m.sessions.retain(|s| s != session);
                let _ = std::fs::write(&path, serde_json::to_string_pretty(&m).unwrap());
            }
        }
    }
}
