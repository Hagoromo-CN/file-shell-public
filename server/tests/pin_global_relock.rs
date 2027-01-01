// pin_global_relock.rs -- U2.1: 全局阈值在锁定到期后必须重新武装（防 30s dead zone）
mod common;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode};
use common::env_setup;
use std::net::SocketAddr;
use std::time::Duration;
use tower::ServiceExt;

async fn hit(router: axum::Router, ip: &str) -> StatusCode {
    let addr: SocketAddr = format!("{ip}:40000").parse().unwrap();
    let mut req = Request::builder()
        .uri("/api/files")
        .header("x-pin", "000000")
        .body(Body::empty())
        .unwrap();
    req.extensions_mut().insert(ConnectInfo(addr));
    router.oneshot(req).await.unwrap().status()
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn global_lock_relocks_after_expiry() {
    let (_g, router, _rt, _pin) = env_setup();
    file_shell::reset_pin_limits();

    // 阶段 1：21 个不同 IP → 第 20 次起全局锁定
    let mut first = 0;
    for i in 0..21 {
        if hit(router.clone(), &format!("10.5.0.{i}")).await == StatusCode::TOO_MANY_REQUESTS {
            first += 1;
        }
    }
    assert!(first > 0, "global threshold must trip at 20 failures");

    // 阶段 2：等锁定窗口(30s)过期，再打 40 次 —— 必须在 20 次内重新锁定
    tokio::time::sleep(Duration::from_secs(32)).await;
    let mut second = 0;
    for i in 0..40 {
        if hit(router.clone(), &format!("10.6.0.{i}")).await == StatusCode::TOO_MANY_REQUESTS {
            second += 1;
        }
    }
    assert!(
        second > 0,
        "dead zone: global limit never re-arms after the lock window expires"
    );
}
