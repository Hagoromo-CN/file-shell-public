// smoke.rs -- minimal passing test: PIN auth on /api/files + C4 rollback + C7 bounded log + C9 clipboard TTL
//
// R3: env_setup hands the guard out (lives to body end).

#![cfg(test)]

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::env_setup;
use tower::ServiceExt;

#[tokio::test]
#[allow(clippy::await_holding_lock)] // R3: serial guard intentionally spans short router awaits (test bodies are short-lived)
async fn smoke_pin_auth() {
    let (_g, router, _rt, pin) = env_setup();

    // Without PIN -> 403
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/files")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN, "no PIN must be 403");

    // With correct PIN -> 200
    let res = router
        .oneshot(
            Request::builder()
                .uri("/api/files")
                .header("x-pin", &pin)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK, "correct PIN must be 200");
}

// C4: manifest sha256 mismatch -> confirm returns ok:false, zero files land
#[tokio::test]
#[allow(clippy::await_holding_lock)] // R3: serial guard intentionally spans short router awaits (test bodies are short-lived)
async fn single_file_hash_mismatch_rolls_back() {
    let (_g, router, _rt, pin) = env_setup();

    // 1. Register manifest with sha256 = all zeros
    let manifest = serde_json::json!({
        "files": [{"name": "hello.txt", "size": 5, "sha256": "0000000000000000000000000000000000000000000000000000000000000000"}]
    });
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload/request")
                .method("POST")
                .header("x-pin", &pin)
                .header("content-type", "application/json")
                .body(Body::from(manifest.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let request_id: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let request_id = request_id["request_id"].as_str().unwrap().to_string();

    // 2. Upload file via /api/upload (single-shot path)
    let form = format!(
        "--b\r\nContent-Disposition: form-data; name=\"request\"\r\n\r\n{}\r\n--b\r\nContent-Disposition: form-data; name=\"files\"; filename=\"hello.txt\"\r\n\r\nhello\r\n--b--\r\n",
        request_id
    );
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload")
                .method("POST")
                .header("x-pin", &pin)
                .header("content-type", "multipart/form-data; boundary=b")
                .body(Body::from(form))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK, "upload must stage file");

    // 3. Confirm accept -> server re-verifies sha256, mismatch -> ok:false
    let confirm = serde_json::json!({ "request_id": request_id, "accept": true });
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload/confirm")
                .method("POST")
                .header("x-pin", &pin)
                .header("content-type", "application/json")
                .body(Body::from(confirm.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["ok"], false, "hash mismatch must return ok:false");
    assert!(
        v["corrupted"]
            .as_array()
            .map(|a| !a.is_empty())
            .unwrap_or(false),
        "must report corrupted files"
    );

    // 4. downloads must be empty (zero landing)
    let dl = std::env::var("FILE_SHELL_DIR").unwrap();
    let entries = std::fs::read_dir(&dl).unwrap();
    assert_eq!(entries.count(), 0, "downloads must be empty after rollback");
}

// C7: log channel capacity is bounded (4096)
#[test]
fn log_queue_is_bounded() {
    let (_g, _router, _rt, _pin) = env_setup();
    let cap = file_shell::logger::channel_capacity();
    assert_eq!(
        cap,
        Some(4096),
        "log channel must be bounded at 4096, got {:?}",
        cap
    );
}

// C9: clipboard expires after 24h TTL
#[tokio::test]
#[allow(clippy::await_holding_lock)] // R3: serial guard intentionally spans short router awaits (test bodies are short-lived)
async fn clipboard_expires_after_ttl() {
    let (_g, router, runtime, pin) = env_setup();

    // 1. Send clipboard text
    let body = serde_json::json!({ "text": "hello clipboard" });
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/clipboard/send")
                .method("POST")
                .header("x-pin", &pin)
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK, "send must 200");

    // 2. Tamper mtime to now-25h
    let cb_file = runtime.path().join(".server-state").join("clipboard.json");
    if let Ok(text) = std::fs::read_to_string(&cb_file) {
        if let Ok(mut data) = serde_json::from_str::<serde_json::Value>(&text) {
            let old_mtime = crate_now_secs() - 25.0 * 3600.0;
            data["mtime"] = serde_json::json!(old_mtime);
            let _ = std::fs::write(&cb_file, data.to_string());
        }
    }

    // 3. GET /api/clipboard -> empty text, file deleted
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/clipboard")
                .header("x-pin", &pin)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let body = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["text"], "", "expired clipboard must return empty text");
    assert!(!cb_file.exists(), "expired clipboard file must be deleted");
}

// Helper for C9 test
fn crate_now_secs() -> f64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}
