// common/mod.rs -- test helpers: thin wrapper around file_shell::build_router
//
// T1.2 will split the Router and change its signature; at that point only
// this wrapper needs updating, not every test file.

use file_shell::build_router;
use axum::Router;

/// Build a test router with PIN gate enabled.
/// The router internally calls load_or_create_pin() which writes to
/// <runtime>/.server-state/pin -- tests must set FILE_SHELL_RUNTIME_DIR first.
pub fn test_router() -> Router {
    build_router(0)
}
