// smoke.rs -- minimal passing test: PIN auth on /api/files
//
// Must pass before any PR1 changes. Uses temp runtime dir + serial execution
// to avoid polluting global singleton state (SERVER_PIN, DOWNLOAD_DIR, logger).

#![cfg(test)]

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::{test_router, serial};
use file_shell::load_or_create_pin;
use tower::ServiceExt;
use tempfile::TempDir;

/// Serialize all tests via a global mutex (SERVER_PIN/DOWNLOAD_DIR are singletons).
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[tokio::test]
async fn smoke_pin_auth() {
    let _g = serial();
    let _guard = SERIAL.lock().unwrap();

    // Temp runtime dir -- build_router writes pin/logs/uploads here
    let runtime = TempDir::new().unwrap();
    std::env::set_var("FILE_SHELL_RUNTIME_DIR", runtime.path());
    std::env::set_var("FILE_SHELL_DIR", runtime.path().join("downloads"));

    let router = test_router();
    let pin = load_or_create_pin();

    // Without PIN -> 403
    let res = router
        .clone()
        .oneshot(Request::builder().uri("/api/files").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN, "no PIN must be 403");

    // With correct PIN -> 200
    let res = router
        .oneshot(
            Request::builder()
                .uri("/api/files")
                .header("x-pin", &pin)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK, "correct PIN must be 200");
}
