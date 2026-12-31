// pin_access.rs -- N1: /api/pin three-state Origin check
//
// R-8: every "reject" case must also have a "real client" case (no Origin, no custom headers).

#![cfg(test)]

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::{test_router, serial};
use tower::ServiceExt;
use tempfile::TempDir;

#[tokio::test]
async fn pin_no_origin_allowed() {
    let _g = serial();
    // N1: GET /api/pin with NO headers -> 200 (same-origin browser GET)
    let runtime = TempDir::new().unwrap();
    std::env::set_var("FILE_SHELL_RUNTIME_DIR", runtime.path());
    std::env::set_var("FILE_SHELL_DIR", runtime.path().join("downloads"));
    let router = test_router();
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
async fn pin_cross_origin_rejected() {
    let _g = serial();
    // N1: Origin: https://evil.example -> 403, no ACAO
    let runtime = TempDir::new().unwrap();
    std::env::set_var("FILE_SHELL_RUNTIME_DIR", runtime.path());
    std::env::set_var("FILE_SHELL_DIR", runtime.path().join("downloads"));
    let router = test_router();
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
    assert_eq!(res.status(), StatusCode::FORBIDDEN, "cross-origin /api/pin must 403");
    assert!(res.headers().get("access-control-allow-origin").is_none(), "must not have ACAO");
}

#[tokio::test]
async fn pin_same_origin_ok() {
    let _g = serial();
    // N1: Origin: http://127.0.0.1:8765 -> 200
    let runtime = TempDir::new().unwrap();
    std::env::set_var("FILE_SHELL_RUNTIME_DIR", runtime.path());
    std::env::set_var("FILE_SHELL_DIR", runtime.path().join("downloads"));
    let router = test_router();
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
    assert_eq!(res.status(), StatusCode::OK, "same-origin /api/pin must 200");
}

#[tokio::test]
async fn pin_sec_fetch_cross_site_rejected() {
    let _g = serial();
    // N1: no Origin + Sec-Fetch-Site: cross-site -> 403
    let runtime = TempDir::new().unwrap();
    std::env::set_var("FILE_SHELL_RUNTIME_DIR", runtime.path());
    std::env::set_var("FILE_SHELL_DIR", runtime.path().join("downloads"));
    let router = test_router();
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
    assert_eq!(res.status(), StatusCode::FORBIDDEN, "Sec-Fetch-Site: cross-site must 403");
}
