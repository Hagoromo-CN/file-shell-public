// sha_required.rs -- T02: 缺 sha / 读失败 / 哈希不符，三种都必须 4xx 且不落地
mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::env_setup;
use tower::ServiceExt;

async fn post(
    router: axum::Router,
    uri: &str,
    pin: &str,
    body: String,
) -> (StatusCode, serde_json::Value) {
    let res = router
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(uri)
                .header("x-pin", pin)
                .header("content-type", "application/json")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    let st = res.status();
    let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    (
        st,
        serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null),
    )
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn missing_sha_is_rejected_with_code() {
    let (_g, local, _rt, pin) = env_setup();
    let (st, v) = post(
        local,
        "/api/upload/request",
        &pin,
        r#"{"files":[{"name":"a.bin","size":3}]}"#.to_string(),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "missing sha must be 400: {v}");
    assert_eq!(
        v["code"], "sha_required",
        "frontend needs a machine-readable code"
    );
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn bad_sha_format_is_rejected() {
    let (_g, local, _rt, pin) = env_setup();
    let (st, _) = post(
        local,
        "/api/upload/request",
        &pin,
        r#"{"files":[{"name":"a.bin","size":3,"sha256":"xyz"}]}"#.to_string(),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn healthy_manifest_is_accepted() {
    let (_g, local, _rt, pin) = env_setup();
    let sha = "0".repeat(64);
    let (st, _) = post(
        local,
        "/api/upload/request",
        &pin,
        format!(r#"{{"files":[{{"name":"a.bin","size":3,"sha256":"{sha}"}}]}}"#),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
}
