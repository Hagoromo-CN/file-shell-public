// common/mod.rs -- test helpers: thin wrapper around file_shell::build_router
//
// R3: env_setup hands the guard OUT -- caller must bind it as a named value
// (`let (_g, ...) = env_setup();`) so it lives until the body scope ends.
// `let _ = ...` would drop it immediately and parallel tests would swap the
// process-wide FILE_SHELL_* env vars under each other's feet.

use axum::Router;
use file_shell::build_router;
use std::sync::Mutex;
use std::sync::MutexGuard;
use tempfile::TempDir;

/// Global serial lock -- all tests share one mutex to avoid env-var races.
static SERIAL: Mutex<()> = Mutex::new(());

/// Acquire the serial lock. Uses into_inner() to recover from poisoning
/// (one test panicking shouldn't kill all subsequent tests).
pub fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

/// R3: env + router + pin, WITH the guard handed out as the first return value.
/// The caller MUST write `let (_g, router, _rt, pin) = common::env_setup();`
/// -- `_g` as a named binding lives until the test body ends; `let _ =` drops instantly.
pub fn env_setup() -> (MutexGuard<'static, ()>, Router, TempDir, String) {
    let _g = serial();
    let runtime = TempDir::new().unwrap();
    std::env::set_var("FILE_SHELL_RUNTIME_DIR", runtime.path());
    std::env::set_var("FILE_SHELL_DIR", runtime.path().join("downloads"));
    file_shell::reset_allow_root();
    let router = build_router(0);
    file_shell::reset_pin_limits();
    let pin = file_shell::load_or_create_pin();
    (_g, router, runtime, pin)
}

/// Build a test router with PIN gate enabled.
// R3: with_env removed -- env_setup hands the guard out instead.
#[allow(dead_code)]
pub fn test_router() -> Router {
    build_router(0)
}
