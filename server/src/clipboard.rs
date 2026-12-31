//! clipboard.rs — 剪贴板文本互传
//!
//! 简单设计：文本存在 .server-state/clipboard.json（{text, mtime}），
//! 发送方 POST 写入，接收方页面每 5 秒 GET 轮询，比 mtime 决定是否
//! 弹新卡片。比文件轻得多，不做暂存/确认（文本不是文件，
//! confirm 机制的"防塞垃圾"价值主要针对二进制大文件）。

use axum::{http::StatusCode, response::Response, Json};
use serde::{Deserialize, Serialize};

use crate::api_error;

fn clipboard_file() -> std::path::PathBuf {
    crate::runtime_dir()
        .join(".server-state")
        .join("clipboard.json")
}

#[derive(Serialize, Deserialize)]
struct ClipboardData {
    text: String,
    /// 发送时间（Unix 秒）——接收方据此判断"新内容"
    mtime: f64,
}

/// 发送方：写入剪贴板文本。
pub async fn send_clipboard(
    Json(body): Json<ClipboardSend>,
) -> Result<Json<serde_json::Value>, Response> {
    if body.text.len() > 64 * 1024 {
        return Err(api_error(StatusCode::BAD_REQUEST, "文本过长（上限 64KB）"));
    }
    let data = ClipboardData {
        text: body.text,
        mtime: crate::now_secs(),
    };
    let file = clipboard_file();
    if let Some(parent) = file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(&file, serde_json::to_string_pretty(&data).unwrap()).map_err(|e| {
        api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("写剪贴板失败：{e}"),
        )
    })?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct ClipboardSend {
    text: String,
}

/// 接收方：读当前剪贴板文本。C9: expires after 24h (mtime check).
pub async fn get_clipboard() -> Json<serde_json::Value> {
    let mut out = serde_json::json!({ "text": "", "mtime": 0.0 });
    let file = clipboard_file();
    if let Ok(text) = std::fs::read_to_string(&file) {
        if let Ok(data) = serde_json::from_str::<ClipboardData>(&text) {
            // C9: expire after 24h -- return empty and delete file
            let age = crate::now_secs() - data.mtime;
            if age > 24.0 * 3600.0 {
                let _ = std::fs::remove_file(&file);
                return Json(out);
            }
            out["text"] = serde_json::json!(data.text);
            out["mtime"] = serde_json::json!(data.mtime);
        }
    }
    Json(out)
}
