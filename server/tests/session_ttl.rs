// session_ttl.rs -- T08: 会话 TTL 30min（纯函数单测，不碰进程级 env/全局）
use file_shell::sweep_sessions_at;
use std::fs;
use std::time::{Duration, SystemTime};

fn mk_session(root: &std::path::Path, name: &str) {
    let d = root.join(".uploads").join(name);
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("0.part"), b"x").unwrap();
}

#[test]
fn under_ttl_survives_over_ttl_swept() {
    let root = tempfile::TempDir::new().unwrap();
    let base = SystemTime::now(); // 目录 mtime ≈ base
    mk_session(root.path(), "s1");

    // 注入 now = base+10min → age 10min < 30min → 0 个被删
    assert_eq!(
        sweep_sessions_at(root.path(), base + Duration::from_secs(600), 1800.0),
        0
    );
    assert!(
        root.path().join(".uploads").join("s1").exists(),
        "30 分钟内必须保留"
    );

    // 注入 now = base+40min → age 40min > 30min → 删掉
    assert_eq!(
        sweep_sessions_at(root.path(), base + Duration::from_secs(2400), 1800.0),
        1
    );
    assert!(
        !root.path().join(".uploads").join("s1").exists(),
        "超 30 分钟必须清掉"
    );
}

#[test]
fn ttl_constant_is_30_minutes() {
    assert_eq!(file_shell::SESSION_TTL_SECS, 1800.0, "TTL 必须是 30 分钟");
}

#[test]
fn underscore_and_dot_dirs_are_not_sessions() {
    let root = tempfile::TempDir::new().unwrap();
    fs::create_dir_all(root.path().join(".uploads").join("_pending")).unwrap();
    fs::create_dir_all(root.path().join(".uploads").join(".hidden")).unwrap();
    let removed = sweep_sessions_at(
        root.path(),
        SystemTime::now() + Duration::from_secs(99999),
        1800.0,
    );
    assert_eq!(removed, 0, "_pending/.hidden 不是会话，不得被清");
}
