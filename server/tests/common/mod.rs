// common/mod.rs -- test helpers: thin wrapper around file_shell::build_router
//
// C3: unified serialization via common::serial() + common::with_env()
// Guard lives in common (single source), not scattered across test files.

use axum::Router;
use file_shell::build_router;
use std::sync::Mutex;
use std::sync::MutexGuard;
use tempfile::TempDir;

/// Global serial lock -- all tests share one mutex to avoid env var races.
static SERIAL: Mutex<()> = Mutex::new(());

/// Acquire the serial lock. Uses into_inner() to recover from poisoning
/// (one test panicking shouldn't kill all subsequent tests).
pub fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

/// Run a test body with env vars set + serial lock held for the entire body.
/// C3: guard lives for the whole test body, not just setup().
// C15: shared test helpers -- used by a subset of test files (smoke/blockers/cors/pin_access),
// not all, so dead_code lint fires when a given test binary doesn't reference them.
#[allow(dead_code)]
pub fn with_env<T>(f: impl FnOnce(Router, TempDir, String) -> T) -> T {
    let _g = serial();
    let runtime = TempDir::new().unwrap();
    std::env::set_var("FILE_SHELL_RUNTIME_DIR", runtime.path());
    std::env::set_var("FILE_SHELL_DIR", runtime.path().join("downloads"));
    let router = build_router(0);
    let pin = file_shell::load_or_create_pin();
    f(router, runtime, pin)
}

/// Build a test router with PIN gate enabled.
// C15: see #[allow(dead_code)] on with_env (shared helper subset).
#[allow(dead_code)]
pub fn test_router() -> Router {
    build_router(0)
}
