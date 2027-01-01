// cors_port.rs -- T07: 随机端口下回环 Origin 仍被接受（旧写死 8765 会 403）
mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::env_setup;
use tower::ServiceExt;

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn random_port_loopback_origin_allowed() {
    let (_g, router, _rt, _pin) = env_setup(); // build_router(0) = 随机端口
    let st = router
        .oneshot(
            Request::builder()
                .uri("/api/pin")
                .header("origin", "http://127.0.0.1:53127")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap()
        .status();
    assert_eq!(
        st,
        StatusCode::OK,
        "loopback origin on random port must pass"
    );
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn non_loopback_origin_still_rejected() {
    let (_g, router, _rt, _pin) = env_setup();
    let st = router
        .oneshot(
            Request::builder()
                .uri("/api/pin")
                .header("origin", "http://192.168.1.9:53127")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap()
        .status();
    assert_eq!(st, StatusCode::FORBIDDEN);
}

// T07 补充（卡的两条走 GET 路径，Origin 白名单已被 T00 修过；写死 8765 只剩在
// cors_local 的 OPTIONS preflight 分支 —— 这条真正走那个分支）：
// 随机端口回环 Origin 的 preflight 必须 204（旧写死数组会 403）
#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn preflight_random_port_loopback_allowed() {
    let (_g, router, _rt, _pin) = env_setup();
    let st = router
        .oneshot(
            Request::builder()
                .method("OPTIONS")
                .uri("/api/upload")
                .header("origin", "http://127.0.0.1:53127")
                .header("access-control-request-headers", "x-pin")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap()
        .status();
    assert_eq!(
        st,
        StatusCode::NO_CONTENT,
        "preflight from loopback origin on random port must be 204"
    );
}
