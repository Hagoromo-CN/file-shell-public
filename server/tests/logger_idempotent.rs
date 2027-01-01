// logger_idempotent.rs -- U7: init() must not spawn a second writer thread
// cfg: thread-count check is Linux-only (/proc); mod gated with the test so
// non-Linux builds compile to zero tests without dead-code warnings.
#[cfg(target_os = "linux")]
mod common;

#[cfg(target_os = "linux")]
#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn logger_init_is_idempotent() {
    let (_g, _router, _rt, _pin) = common::env_setup();
    // 再调两次（build_router 已调过一次）
    file_shell::logger::init();
    file_shell::logger::init();
    std::thread::sleep(std::time::Duration::from_millis(200));

    let mut n = 0usize;
    for entry in std::fs::read_dir("/proc/self/task").unwrap() {
        let p = entry.unwrap().path().join("comm");
        if let Ok(name) = std::fs::read_to_string(&p) {
            if name.trim() == "file-shell-logger" {
                n += 1;
            }
        }
    }
    assert_eq!(n, 1, "exactly one logger writer thread must exist, got {n}");
}
