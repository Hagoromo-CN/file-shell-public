// cors.rs -- T0.1: CORS must not leak PIN to cross-origin, OPTIONS must 204
//
// R-1: never return Access-Control-Allow-Origin: * on local routes.
// C3: use common::serial() for mutex lock

#![cfg(test)]

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::{serial, test_router};
use tower::ServiceExt;

#[tokio::test]
#[allow(clippy::await_holding_lock)] // C15: serial guard intentionally spans await -- short router calls, blocking runtime thread is safe
async fn cors_cross_origin_pin_forbidden() {
    let _g = serial();
    let runtime = tempfile::TempDir::new().unwrap();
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
    assert_eq!(
        res.status(),
        StatusCode::FORBIDDEN,
        "cross-origin /api/pin must 403"
    );
    assert!(
        res.headers().get("access-control-allow-origin").is_none(),
        "cross-origin must not get ACAO header"
    );
}

#[tokio::test]
#[allow(clippy::await_holding_lock)] // C15: serial guard intentionally spans await -- short router calls, blocking runtime thread is safe
async fn cors_same_origin_pin_allowed() {
    let _g = serial();
    let runtime = tempfile::TempDir::new().unwrap();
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
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "same-origin /api/pin must 200"
    );
}

#[tokio::test]
#[allow(clippy::await_holding_lock)] // C15: serial guard intentionally spans await -- short router calls, blocking runtime thread is safe
async fn cors_options_preflight_204() {
    let _g = serial();
    let runtime = tempfile::TempDir::new().unwrap();
    std::env::set_var("FILE_SHELL_RUNTIME_DIR", runtime.path());
    std::env::set_var("FILE_SHELL_DIR", runtime.path().join("downloads"));
    let router = test_router();

    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .method("OPTIONS")
                .uri("/api/upload")
                .header("origin", "http://127.0.0.1:8765")
                .header("access-control-request-headers", "x-pin")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        res.status(),
        StatusCode::NO_CONTENT,
        "OPTIONS preflight must 204, got {}",
        res.status()
    );
}
