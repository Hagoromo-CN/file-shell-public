// external_scope.rs -- T0.2: external router only exposes sender-side endpoints
//
// R-2: /api/logs, /api/pin/set, /api/dir, /api/upload/confirm, /api/upload/requests
// must NOT be on external router.

#![cfg(test)]

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use file_shell::build_external_router;
use tower::ServiceExt;
use tempfile::TempDir;

fn setup() -> (axum::Router, TempDir, String) {
    let runtime = TempDir::new().unwrap();
    std::env::set_var("FILE_SHELL_RUNTIME_DIR", runtime.path());
    std::env::set_var("FILE_SHELL_DIR", runtime.path().join("downloads"));
    let pin = file_shell::load_or_create_pin();
    let router = build_external_router(8765);
    (router, runtime, pin)
}

// T0.2: /api/logs not on external router -> 404
#[tokio::test]
async fn external_no_logs() {
    let (router, _rt, _pin) = setup();
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/logs")
                .header("x-pin", &_pin)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND, "/api/logs must 404 on external");
}

// T0.2: /api/pin not on external router -> 404
#[tokio::test]
async fn external_no_pin() {
    let (router, _rt, _pin) = setup();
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
    assert_eq!(res.status(), StatusCode::NOT_FOUND, "/api/pin must 404 on external");
}

// T0.2: /api/pin/set not on external router -> 404
#[tokio::test]
async fn external_no_pin_set() {
    let (router, _rt, _pin) = setup();
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/pin/set")
                .method("POST")
                .header("x-pin", &_pin)
                .header("content-type", "application/json")
                .body(Body::from(r#"{"pin":"123456"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND, "/api/pin/set must 404 on external");
}

// T0.2: /api/files not on external router -> 404
#[tokio::test]
async fn external_no_files() {
    let (router, _rt, _pin) = setup();
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/files")
                .header("x-pin", &_pin)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND, "/api/files must 404 on external");
}

// T0.2: /api/upload/confirm not on external router -> 404
#[tokio::test]
async fn external_no_confirm() {
    let (router, _rt, _pin) = setup();
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload/confirm")
                .method("POST")
                .header("x-pin", &_pin)
                .header("content-type", "application/json")
                .body(Body::from(r#"{"request_id":"test","accept":true}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND, "/api/upload/confirm must 404 on external");
}

// T0.2: /api/clipboard not on external router -> 404
#[tokio::test]
async fn external_no_clipboard() {
    let (router, _rt, _pin) = setup();
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/clipboard")
                .header("x-pin", &_pin)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND, "/api/clipboard must 404 on external");
}

// T0.2: /api/info IS on external router -> 200
#[tokio::test]
async fn external_has_info() {
    let (router, _rt, _pin) = setup();
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/info")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK, "/api/info must 200 on external");
}

// T0.2: /api/upload/chunk IS on external router -> 400 (missing session, not 404)
#[tokio::test]
async fn external_has_upload_chunk() {
    let (router, _rt, _pin) = setup();
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload/chunk")
                .method("POST")
                .header("x-pin", &_pin)
                .body(Body::from("--b\r\nContent-Disposition: form-data; name=\"session\"\r\n\r\nabc\r\n--b--\r\n"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(
        res.status() != StatusCode::NOT_FOUND,
        "/api/upload/chunk must be reachable on external (not 404), got {}",
        res.status()
    );
}
