// auth_check.rs -- T01a: /api/auth/check 在 local 与 external 都必须存在且受 PIN 门禁
mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::env_setup;
use tower::ServiceExt;

async fn hit(router: axum::Router, uri: &str, pin: &str) -> StatusCode {
    let mut b = Request::builder().uri(uri);
    if !pin.is_empty() {
        b = b.header("x-pin", pin);
    }
    router
        .oneshot(b.body(Body::empty()).unwrap())
        .await
        .unwrap()
        .status()
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn external_auth_check_works() {
    let (_g, _local, _rt, pin) = env_setup();
    let ext = file_shell::build_external_router(0);
    assert_eq!(
        hit(ext.clone(), "/api/auth/check", &pin).await,
        StatusCode::OK
    );
    assert_eq!(
        hit(ext.clone(), "/api/auth/check", "000000").await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        hit(ext.clone(), "/api/auth/check", "").await,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn local_auth_check_works() {
    let (_g, local, _rt, pin) = env_setup();
    assert_eq!(
        hit(local.clone(), "/api/auth/check", &pin).await,
        StatusCode::OK
    );
    assert_eq!(
        hit(local.clone(), "/api/auth/check", "000000").await,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn external_still_has_no_files_route() {
    // D-1: external 只做发送 —— 这条 404 断言必须一直保持
    let (_g, _local, _rt, pin) = env_setup();
    let ext = file_shell::build_external_router(0);
    assert_eq!(
        hit(ext.clone(), "/api/files", &pin).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        hit(ext, "/api/download-token?filename=a", &pin).await,
        StatusCode::NOT_FOUND
    );
}
