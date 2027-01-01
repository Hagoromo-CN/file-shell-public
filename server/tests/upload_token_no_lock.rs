// upload_token_no_lock.rs -- U3.1: 过期/作废 token 的 403 不得计入 PIN 失败
mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::env_setup;
use tower::ServiceExt;

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn stale_token_does_not_lock_self() {
    let (_g, router, rt, pin) = env_setup();
    file_shell::reset_pin_limits();
    let dl = rt.path().join("downloads");
    std::fs::create_dir_all(&dl).unwrap();
    std::fs::write(dl.join("t.bin"), b"x").unwrap();

    for _ in 0..6 {
        let res = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/download/t.bin?dt=deadbeefdeadbeefdeadbeefdeadbeef")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            res.status(),
            StatusCode::FORBIDDEN,
            "stale token must 403, never 429"
        );
    }
    // 合法客户端不得被牵连
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/download/t.bin")
                .header("x-pin", pin.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "legit download must still work"
    );
}
