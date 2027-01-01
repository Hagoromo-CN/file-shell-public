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

// T0.2: /api/logs not on external router -> 404
#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn external_no_logs() {
    let (_g, _local, _rt, _pin) = common::env_setup();
    let router = build_external_router(8765);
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
    assert_eq!(
        res.status(),
        StatusCode::NOT_FOUND,
        "/api/logs must 404 on external"
    );
}

// T0.2: /api/pin not on external router -> 404
#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn external_no_pin() {
    let (_g, _local, _rt, _pin) = common::env_setup();
    let router = build_external_router(8765);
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
    assert_eq!(
        res.status(),
        StatusCode::NOT_FOUND,
        "/api/pin must 404 on external"
    );
}

// T0.2: /api/pin/set not on external router -> 404
#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn external_no_pin_set() {
    let (_g, _local, _rt, _pin) = common::env_setup();
    let router = build_external_router(8765);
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
    assert_eq!(
        res.status(),
        StatusCode::NOT_FOUND,
        "/api/pin/set must 404 on external"
    );
}

// T0.2: /api/files not on external router -> 404
#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn external_no_files() {
    let (_g, _local, _rt, _pin) = common::env_setup();
    let router = build_external_router(8765);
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
    assert_eq!(
        res.status(),
        StatusCode::NOT_FOUND,
        "/api/files must 404 on external"
    );
}

// T0.2: /api/upload/confirm not on external router -> 404
#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn external_no_confirm() {
    let (_g, _local, _rt, _pin) = common::env_setup();
    let router = build_external_router(8765);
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
    assert_eq!(
        res.status(),
        StatusCode::NOT_FOUND,
        "/api/upload/confirm must 404 on external"
    );
}

// T0.2: /api/clipboard not on external router -> 404
#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn external_no_clipboard() {
    let (_g, _local, _rt, _pin) = common::env_setup();
    let router = build_external_router(8765);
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
    assert_eq!(
        res.status(),
        StatusCode::NOT_FOUND,
        "/api/clipboard must 404 on external"
    );
}

// T0.2: /api/info IS on external router -> 200
#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn external_has_info() {
    let (_g, _local, _rt, _pin) = common::env_setup();
    let router = build_external_router(8765);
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
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "/api/info must 200 on external"
    );
}

// T0.2: /api/upload/chunk IS on external router -> 400 (missing session, not 404)
#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn external_has_upload_chunk() {
    let (_g, _local, _rt, _pin) = common::env_setup();
    let router = build_external_router(8765);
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

// C2: external router must NOT have /api/upload (R-4: no adding back routes)
#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn external_rejects_plain_upload() {
    let (_g, _local, _rt, pin) = common::env_setup();
    let router = build_external_router(8765);
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload")
                .method("POST")
                .header("x-pin", &pin)
                .header("content-type", "multipart/form-data; boundary=b")
                .body(Body::from("--b\r\nContent-Disposition: form-data; name=\"request\"\r\n\r\ntest\r\n--b--\r\n"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        res.status(),
        StatusCode::NOT_FOUND,
        "/api/upload must 404 on external (R-4)"
    );
}

// C2: single-chunk flow routes exist on external (request -> chunk -> commit)
#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn external_accepts_single_chunk_flow() {
    let (_g, _local, _rt, pin) = common::env_setup();
    let router = build_external_router(8765);
    // Step 1: request must be reachable (200)
    let manifest = serde_json::json!({
        "files": [{"name": "test.bin", "size": 1024, "sha256": "0000000000000000000000000000000000000000000000000000000000000000"}]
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
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "request route must 200 on external"
    );

    // Step 2: chunk route must be reachable (not 404)
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload/chunk")
                .method("POST")
                .header("x-pin", &pin)
                .header("content-type", "multipart/form-data; boundary=b")
                .body(Body::from("--b\r\n--b--\r\n"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(
        res.status() != StatusCode::NOT_FOUND,
        "chunk route must be reachable on external, got {}",
        res.status()
    );

    // Step 3: commit route must be reachable (not 404)
    let res = router
        .oneshot(
            Request::builder()
                .uri("/api/upload/commit")
                .method("POST")
                .header("x-pin", &pin)
                .header("content-type", "multipart/form-data; boundary=b")
                .body(Body::from("--b\r\n--b--\r\n"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(
        res.status() != StatusCode::NOT_FOUND,
        "commit route must be reachable on external, got {}",
        res.status()
    );
}

// P2-4: /api/hotspot returns plaintext WiFi credentials -- must NEVER be on the external router.
#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn external_no_hotspot() {
    let (_g, _local, _rt, _pin) = common::env_setup();
    let router = build_external_router(8765);
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/hotspot")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        res.status(),
        StatusCode::NOT_FOUND,
        "/api/hotspot must 404 on external (returns plaintext WiFi password)"
    );
}

// T07: external 不得有任何下载端点（D-1: 外部只做发送）
#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn external_has_no_download_route() {
    let (_g, _local, rt, pin) = common::env_setup();
    let dl = rt.path().join("downloads");
    std::fs::create_dir_all(&dl).unwrap();
    std::fs::write(dl.join("secret.bin"), vec![1u8; 32]).unwrap();
    let res = build_external_router(8766)
        .oneshot(
            Request::builder()
                .uri("/download/secret.bin")
                .header("x-pin", pin)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        res.status(),
        StatusCode::NOT_FOUND,
        "external /download 必须 404"
    );
}
