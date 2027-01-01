// names.rs -- T04: 文件名校验必须按分量判断
#[test]
fn component_rules() {
    use file_shell::filenames::is_safe_component;
    for ok in [
        "a..b.txt",
        "a.b",
        "中文名.txt",
        "..hidden",
        "x..",
        "CON.txt",
    ] {
        assert!(is_safe_component(ok), "must accept {ok:?}");
    }
    for bad in ["", ".", "..", "a/b", "a\\b", "C:", "C:x", "a\u{0}b", "a\nb"] {
        assert!(!is_safe_component(bad), "must reject {bad:?}");
    }
}

#[test]
fn rel_path_rules() {
    use file_shell::filenames::is_safe_rel_path;
    for ok in ["a/b.txt", "a..b/c.txt", "docs/x"] {
        assert!(is_safe_rel_path(ok), "must accept {ok:?}");
    }
    for bad in ["/etc/passwd", "\\x", "../x", "a/../b", "a//b", "./a"] {
        assert!(!is_safe_rel_path(bad), "must reject {bad:?}");
    }
}
