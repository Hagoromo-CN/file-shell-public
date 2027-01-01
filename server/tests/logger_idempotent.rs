// logger_idempotent.rs -- U7.1: init() must not spawn a second writer thread
mod common;

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn logger_init_is_idempotent() {
    // env_setup 内的 build_router 已经调过一次 init()
    let (_g, _router, _rt, _pin) = common::env_setup();
    let after_build = file_shell::logger::writer_spawn_count();
    file_shell::logger::init();
    file_shell::logger::init();
    assert_eq!(
        after_build,
        file_shell::logger::writer_spawn_count(),
        "init() must not spawn extra writer threads"
    );
    assert_eq!(
        file_shell::logger::writer_spawn_count(),
        1,
        "exactly one logger writer thread must exist"
    );
}
