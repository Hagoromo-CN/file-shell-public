// cors_external.rs -- T03-A: 锁定 N3 —— external 永不发 ACAO
mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use file_shell::build_external_router;
use tower::ServiceExt;

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn external_preflight_never_returns_acao() {
    let (_g, _local, _rt, _pin) = common::env_setup();
    for origin in ["http://127.0.0.1:34567", "http://192.168.1.50:34567"] {
        let res = build_external_router(8766)
            .oneshot(
                Request::builder()
                    .method("OPTIONS")
                    .uri("/api/upload/request")
                    .header("origin", origin)
                    .header("access-control-request-headers", "x-pin,content-type")
                    .header("access-control-request-method", "POST")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NO_CONTENT, "预检应 204");
        assert!(
            res.headers().get("access-control-allow-origin").is_none(),
            "T03-A: external 不得回显 ACAO（origin={origin}）"
        );
    }
}
