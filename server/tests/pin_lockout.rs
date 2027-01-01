// pin_lockout.rs -- U2: PIN 限速必须不可被 x-forwarded-for 绕过，且不同 IP 互不牵连
mod common;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode};
use common::env_setup;
use std::net::SocketAddr;
use tower::ServiceExt;

/// 发一次 GET /api/files，可注入 ConnectInfo 与任意请求头
async fn hit(router: axum::Router, pin: &str, ip: Option<&str>, xff: Option<&str>) -> StatusCode {
    let mut b = Request::builder().uri("/api/files").header("x-pin", pin);
    if let Some(v) = xff {
        b = b.header("x-forwarded-for", v);
    }
    let mut req = b.body(Body::empty()).unwrap();
    if let Some(v) = ip {
        let addr: SocketAddr = format!("{v}:40000").parse().unwrap();
        req.extensions_mut().insert(ConnectInfo(addr));
    }
    router.oneshot(req).await.unwrap().status()
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn pin_xff_cannot_rotate_buckets() {
    // 轮换 XFF 连错 21 次：修复前恒 403（永不锁定）；修复后必须出现 429
    let (_g, router, _rt, _pin) = env_setup();
    file_shell::reset_pin_limits();
    let mut last = StatusCode::OK;
    for i in 0..21 {
        last = hit(router.clone(), "000000", None, Some(&format!("10.9.9.{i}"))).await;
    }
    assert_eq!(
        last,
        StatusCode::TOO_MANY_REQUESTS,
        "rotating x-forwarded-for must NOT bypass the limiter"
    );
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn pin_distinct_ips_are_independent() {
    // R-8 守卫：A 机连错 5 次后，B 机拿正确 PIN 必须仍能进入
    let (_g, router, _rt, pin) = env_setup();
    file_shell::reset_pin_limits();
    for _ in 0..5 {
        let _ = hit(router.clone(), "000000", Some("10.0.0.2"), None).await;
    }
    let s = hit(router.clone(), &pin, Some("10.0.0.3"), None).await;
    assert_eq!(s, StatusCode::OK, "another client must not be locked out");
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn pin_correct_after_success_resets_counter() {
    // 成功一次必须清掉该 IP 的失败计数（防"攒够 5 次就锁"的误伤）
    let (_g, router, _rt, pin) = env_setup();
    file_shell::reset_pin_limits();
    for _ in 0..4 {
        let _ = hit(router.clone(), "000000", Some("10.0.0.9"), None).await;
    }
    assert_eq!(
        hit(router.clone(), &pin, Some("10.0.0.9"), None).await,
        StatusCode::OK
    );
    // 之后再错 1 次不应立刻 429（计数已清）
    assert_eq!(
        hit(router.clone(), "000000", Some("10.0.0.9"), None).await,
        StatusCode::FORBIDDEN
    );
}
