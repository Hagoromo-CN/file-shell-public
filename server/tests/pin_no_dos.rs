// pin_no_dos.rs -- U2.2: 全局锁定不得挡住持正确 PIN 的合法客户端
mod common;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode};
use common::env_setup;
use std::net::SocketAddr;
use tower::ServiceExt;

async fn hit(router: axum::Router, pin: &str, ip: &str) -> StatusCode {
    let addr: SocketAddr = format!("{ip}:40000").parse().unwrap();
    let mut req = Request::builder()
        .uri("/api/files")
        .header("x-pin", pin)
        .body(Body::empty())
        .unwrap();
    req.extensions_mut().insert(ConnectInfo(addr));
    router.oneshot(req).await.unwrap().status()
}

/// 攻击者用 20 个不同 IP 打满全局阈值后，持正确 PIN 的客户端必须仍然 200
#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn legit_client_survives_global_lock() {
    let (_g, router, _rt, pin) = env_setup();
    file_shell::reset_pin_limits();
    for i in 0..20 {
        let _ = hit(router.clone(), "000000", &format!("10.7.0.{i}")).await;
    }
    // 攻击者的下一个错误 PIN 必须 429
    assert_eq!(
        hit(router.clone(), "000000", "10.7.9.9").await,
        StatusCode::TOO_MANY_REQUESTS
    );
    // 合法客户端必须 200
    assert_eq!(
        hit(router.clone(), &pin, "10.8.0.1").await,
        StatusCode::OK,
        "correct PIN must never be locked out"
    );
}
