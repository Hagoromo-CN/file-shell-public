// pin_access.rs -- N1: /api/pin three-state Origin check
//
// R-8: every "reject" case must also have a "real client" case (no Origin, no custom headers).
// R3: env_setup hands the guard out (lives to body end).

#![cfg(test)]

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::env_setup;
use tower::ServiceExt;

#[tokio::test]
#[allow(clippy::await_holding_lock)] // R3: serial guard intentionally spans short router awaits (test bodies are short-lived)
async fn pin_no_origin_allowed() {
    let (_g, router, _rt, _pin) = env_setup();
    // N1: GET /api/pin with NO headers -> 200 (same-origin browser GET)
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/pin")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK, "no-origin /api/pin must 200");
}

#[tokio::test]
#[allow(clippy::await_holding_lock)] // R3: serial guard intentionally spans short router awaits (test bodies are short-lived)
async fn pin_cross_origin_rejected() {
    let (_g, router, _rt, _pin) = env_setup();
    // N1: Origin: https://evil.example -> 403, no ACAO
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/pin")
                .header("origin", "https://evil.example")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        res.status(),
        StatusCode::FORBIDDEN,
        "cross-origin /api/pin must 403"
    );
    assert!(
        res.headers().get("access-control-allow-origin").is_none(),
        "must not have ACAO"
    );
}

#[tokio::test]
#[allow(clippy::await_holding_lock)] // R3: serial guard intentionally spans short router awaits (test bodies are short-lived)
async fn pin_same_origin_ok() {
    let (_g, router, _rt, _pin) = env_setup();
    // N1: Origin: http://127.0.0.1:8765 -> 200
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/pin")
                .header("origin", "http://127.0.0.1:8765")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "same-origin /api/pin must 200"
    );
}

#[tokio::test]
#[allow(clippy::await_holding_lock)] // R3: serial guard intentionally spans short router awaits (test bodies are short-lived)
async fn pin_sec_fetch_cross_site_rejected() {
    let (_g, router, _rt, _pin) = env_setup();
    // N1: no Origin + Sec-Fetch-Site: cross-site -> 403
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/pin")
                .header("sec-fetch-site", "cross-site")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        res.status(),
        StatusCode::FORBIDDEN,
        "Sec-Fetch-Site: cross-site must 403"
    );
}

// C6: PIN change log must NOT contain old PIN value
#[tokio::test]
#[allow(clippy::await_holding_lock)] // R3: serial guard intentionally spans short router awaits (test bodies are short-lived)
async fn pin_change_log_does_not_contain_old_pin() {
    let (_g, router, runtime, _pin) = env_setup();
    let pin = file_shell::load_or_create_pin();

    // 1. Change PIN from current to "654321"
    let body = serde_json::json!({ "pin": "654321" });
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/pin/set")
                .method("POST")
                .header("x-pin", &pin)
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK, "PIN change must 200");

    // Wait for writer thread to flush log (polls every 10ms)
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;

    // 2. Read log file (in .logs/ subdirectory), assert old PIN not present
    let log_dir = runtime.path().join(".logs");
    let mut old_pin_found = false;
    let mut event_found = false;
    if let Ok(entries) = std::fs::read_dir(&log_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().map(|e| e == "log").unwrap_or(false) {
                if let Ok(text) = std::fs::read_to_string(&path) {
                    if text.contains("PIN changed") {
                        event_found = true;
                    }
                    // Old pin is whatever load_or_create_pin returned before change
                    // After change it's "654321" -- the old value must not appear
                    if text.contains(&pin) && pin != "654321" {
                        old_pin_found = true;
                    }
                }
            }
        }
    }
    assert!(event_found, "log must contain PIN changed event");
    assert!(!old_pin_found, "log must NOT contain old PIN value");
}

// T8: a download token must survive a wrong-filename attempt (not burned), and stay one-time.
#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn download_token_survives_filename_mismatch() {
    let (_g, router, runtime, pin) = env_setup();
    let dl = runtime.path().join("downloads");
    std::fs::create_dir_all(&dl).unwrap();
    std::fs::write(dl.join("a.bin"), b"hello-token").unwrap();
    std::fs::write(dl.join("b.bin"), b"other-token").unwrap();

    // 1) issue a token bound to a.bin
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/download-token?filename=a.bin")
                .header("x-pin", &pin)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK, "token issue must 200");
    let body = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let token = v["token"].as_str().unwrap().to_string();
    assert!(!token.is_empty(), "token must be non-empty");

    // 2) mismatch -- b.bin with a.bin's token -> 403
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/download/b.bin?dt={token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        res.status(),
        StatusCode::FORBIDDEN,
        "wrong filename must 403"
    );

    // 3) correct filename, SAME token -> 200 (mismatch must not have burned it)
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/download/a.bin?dt={token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "token must NOT be burned by a wrong-filename attempt"
    );
    let body = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    assert_eq!(&body[..], b"hello-token", "delivered bytes must match");

    // 4) reuse after successful delivery -> 403 (one-time still holds)
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/download/a.bin?dt={token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        res.status(),
        StatusCode::FORBIDDEN,
        "token must be one-time"
    );
}
