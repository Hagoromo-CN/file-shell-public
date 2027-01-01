// security.rs -- U1: /api/dir/list must not escape allow_root via `..`
mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::env_setup;
use tower::ServiceExt;

/// 取真实 allow_root：/api/info 报的 download_dir 的父目录
async fn real_root(router: axum::Router, pin: &str) -> String {
    let res = router
        .oneshot(
            Request::builder()
                .uri("/api/info")
                .header("x-pin", pin)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let dl = v["download_dir"].as_str().unwrap().to_string();
    std::path::Path::new(&dl)
        .parent()
        .unwrap()
        .to_string_lossy()
        .to_string()
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn dir_list_rejects_parent_dir_traversal() {
    let (_g, router, _rt, pin) = env_setup();
    let root = real_root(router.clone(), &pin).await;
    let uri = format!("/api/dir/list?path={root}/../..");
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(uri)
                .header("x-pin", pin.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        res.status(),
        StatusCode::FORBIDDEN,
        "dir/list must reject `..`"
    );
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn dir_list_allows_root() {
    let (_g, router, _rt, pin) = env_setup();
    let root = real_root(router.clone(), &pin).await;
    let uri = format!("/api/dir/list?path={root}");
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(uri)
                .header("x-pin", pin.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK, "root must stay listable");
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn dir_list_parent_of_root_is_empty() {
    let (_g, router, _rt, pin) = env_setup();
    let root = real_root(router.clone(), &pin).await;
    let uri = format!("/api/dir/list?path={root}");
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(uri)
                .header("x-pin", pin.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        v["parent"],
        serde_json::json!(""),
        "parent of root must be empty"
    );
}
