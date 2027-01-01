// pin_reader.rs -- T00: PIN 只允许回环对端读取；x-fs-shell 豁免必须删除
mod common;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode};
use common::env_setup;
use std::net::SocketAddr;
use tower::ServiceExt;

async fn get_pin(
    router: axum::Router,
    ip: &str,
    origin: Option<&str>,
    shell: bool,
) -> (StatusCode, String) {
    let addr: SocketAddr = format!("{ip}:5000").parse().unwrap();
    let mut b = Request::builder().uri("/api/pin");
    if let Some(o) = origin {
        b = b.header("origin", o);
    }
    if shell {
        b = b.header("x-fs-shell", "1");
    }
    let mut req = b.body(Body::empty()).unwrap();
    req.extensions_mut().insert(ConnectInfo(addr));
    let res = router.oneshot(req).await.unwrap();
    let st = res.status();
    let bytes = axum::body::to_bytes(res.into_body(), 4096).await.unwrap();
    (st, String::from_utf8_lossy(&bytes).to_string())
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn lan_peer_cannot_read_pin() {
    let (_g, router, _rt, pin) = env_setup();
    let (st, body) = get_pin(router, "192.168.1.77", None, false).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "LAN peer must not read PIN");
    assert!(!body.contains(&pin), "PIN must not leak: {body}");
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn loopback_peer_can_read_pin() {
    let (_g, router, _rt, pin) = env_setup();
    let (st, body) = get_pin(router, "127.0.0.1", None, false).await;
    assert_eq!(st, StatusCode::OK, "local UI must still read PIN");
    assert!(body.contains(&pin));
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn shell_header_is_not_a_bypass() {
    let (_g, router, _rt, _pin) = env_setup();
    let (st, _) = get_pin(router, "192.168.1.77", Some("http://evil.example"), true).await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "x-fs-shell must not bypass the whitelist"
    );
}
