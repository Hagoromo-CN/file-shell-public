// pin_fail_ttl.rs -- U17: 1..4 次的"部分失败"条目必须按 TTL 回收
mod common;

use common::env_setup;

#[test]
#[allow(clippy::await_holding_lock)]
fn partial_failures_expire() {
    let (_g, _router, _rt, _pin) = env_setup();
    assert_eq!(file_shell::pin_fail_entry_count(), 0);

    // 100 个 IP 各错 1 次（远低于 per-IP 的 5 次锁阈值）
    for i in 0..100 {
        file_shell::pin_record_failure_for(&format!("10.12.0.{i}"));
    }
    assert_eq!(file_shell::pin_fail_entry_count(), 100);

    // 一小时后 sweep：这些条目必须全部被回收
    let future = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 3600;
    let removed = file_shell::purge_pin_fails_at(future);
    assert!(
        removed >= 100,
        "stale partial-failure entries must be reclaimed (removed={removed})"
    );
    assert!(file_shell::pin_fail_entry_count() <= 20);
}
