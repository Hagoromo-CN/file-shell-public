// info_scope.rs -- T06: external /api/info 必须脱敏；local 保持原字段
mod common;

use axum::body::Body;
use axum::http::Request;
use common::env_setup;
use tower::ServiceExt;

async fn info_json(router: axum::Router) -> serde_json::Value {
    let res = router
        .oneshot(
            Request::builder()
                .uri("/api/info")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn external_info_is_redacted() {
    let (_g, _local, _rt, _pin) = env_setup();
    let v = info_json(file_shell::build_external_router(0)).await;
    assert_eq!(v["mode"], "external");
    for k in ["download_dir", "hostname", "ips", "urls"] {
        assert!(
            v.get(k).is_none(),
            "external /api/info must not expose {k}: {v}"
        );
    }
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn local_info_keeps_fields() {
    let (_g, local, _rt, _pin) = env_setup();
    let v = info_json(local).await;
    assert_eq!(v["mode"], "local");
    assert!(v.get("download_dir").is_some());
    assert!(v.get("urls").is_some());
}
