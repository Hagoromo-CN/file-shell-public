// server/tests/confirm_empty_accept.rs
// W1: 接收端在"发送端一个字节都没传来"时点接收 —— 不得报成功
#![cfg(test)]
mod common;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::env_setup;
use tower::ServiceExt;

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn accept_with_no_bytes_must_not_succeed() {
    let (_g, router, _rt, pin) = env_setup();
    let sha = "a".repeat(64);
    let body = format!(r#"{{"files":[{{"name":"never.bin","size":12345,"sha256":"{sha}"}}]}}"#);
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/upload/request")
                .header("x-pin", &pin)
                .header("content-type", "application/json")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK, "报备必须成功");
    let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let rid = v["request_id"].as_str().expect("request_id").to_string();

    let res = router
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/upload/confirm")
                .header("x-pin", &pin)
                .header("content-type", "application/json")
                .body(Body::from(format!(
                    r#"{{"request_id":"{rid}","accept":true}}"#
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        v["accepted"],
        serde_json::json!(false),
        "一个字节都没传，accepted 必须是 false"
    );
    assert_eq!(v["ok"], serde_json::json!(false), "不得报成功");
    assert!(
        v["missing"]
            .as_array()
            .map(|a| a.iter().any(|x| x == "never.bin"))
            .unwrap_or(false),
        "必须报出缺失文件名"
    );
}
