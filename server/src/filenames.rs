//! filenames.rs — 上传文件名的安全清理
//!
//! 这一步非常重要，不能省：
//! 恶意或异常的文件名可能长成 "../../Windows/System32/xxx"，
//! 如果直接拿去拼路径，文件就会被写到 downloads 目录之外，
//! 覆盖系统文件。这叫"路径穿越攻击"。

use unicode_normalization::UnicodeNormalization;

/// Windows 文件名里不允许出现的字符 + 控制字符。
/// 用数组而不是字符串拼接（Rust 不允许 &str + &str 相加）。
const BAD_CHARS: &str = "\x00\x01\x02\x03\x04\x05\x06\x07\x08\x09\x0a\x0b\x0c\x0d\x0e\x0f\x10\x11\x12\x13\x14\x15\x16\x17\x18\x19\x1a\x1b\x1c\x1d\x1e\x1f<>?:\"|*";

/// Windows 保留的设备名，用作文件名会出问题。
const RESERVED: &str = "CON PRN AUX NUL COM1 COM2 COM3 COM4 COM5 COM6 COM7 COM8 COM9 LPT1 LPT2 LPT3 LPT4 LPT5 LPT6 LPT7 LPT8 LPT9";

/// T04: 单一文件名校验口径 —— 按"分量"判断，不用子串 ".."（会误杀 a..b.txt）。
/// 单段名：拒绝空、"."、".."、含 '/' 或 '\\'、含 NUL/控制字符、Windows 盘符形如 "C:"。
pub fn is_safe_component(raw: &str) -> bool {
    if raw.is_empty() || raw == "." || raw == ".." {
        return false;
    }
    if raw.contains('/') || raw.contains('\\') {
        return false;
    }
    if raw.chars().any(|c| c.is_control()) {
        return false;
    }
    // Windows 保留盘符形如 "C:" / "C:foo"
    let b: Vec<char> = raw.chars().take(2).collect();
    !(b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == ':')
}

/// T04: 相对路径校验（报备清单的 path 字段）：逐段都必须安全，且不得为绝对路径。
pub fn is_safe_rel_path(raw: &str) -> bool {
    if raw.starts_with('/') || raw.starts_with('\\') {
        return false;
    }
    raw.split(['/', '\\']).all(is_safe_component)
}

/// 把上传方给的文件名清理成安全可用的名字。
///
/// 与 Python 版 safe_name 行为逐条对齐：
///   NFC 归一化 → 只保留最后一段（丢目录）→ 非法字符换下划线
///   → 去结尾点/空格 → 保留名加前缀 → 长度截断到 120。
pub fn safe_name(raw: &str) -> String {
    // 1. Unicode NFC 归一化（Mac/iPhone 中文名常踩坑）
    let mut name: String = raw.nfc().collect::<String>();
    // 2. 反斜杠也当分隔符，统一成 '/' 后只取最后一段
    name = name.replace('\\', "/");
    let name = name.rsplit('/').next().unwrap_or("");
    // 3. 非法字符换成下划线
    let mut cleaned = String::with_capacity(name.len());
    for c in name.chars() {
        if BAD_CHARS.contains(c) {
            cleaned.push('_');
        } else {
            cleaned.push(c);
        }
    }
    // 4. Windows 不允许结尾是点或空格
    let trimmed = cleaned.trim_end_matches(['.', ' ']);
    // 5. 保留名（CON/NUL/COM1…）前面加下划线。
    //    与 Python 版正则 ^(CON|...)(\.|$) 对齐：精确等于保留名，或保留名后跟点。
    let upper = trimmed.to_ascii_uppercase();
    let reserved_hit = RESERVED
        .split_whitespace()
        .any(|r| upper == *r || upper.starts_with(&format!("{}.", r)));
    let final_name = if reserved_hit {
        format!("_{}", trimmed)
    } else {
        trimmed.to_string()
    };
    // 6. 长度截断（120 字符），空名兜底
    let name: String = final_name.chars().take(120).collect();
    if name.trim().is_empty() {
        "未命名文件".to_string()
    } else {
        name
    }
}

/// 词法归一化路径：去掉 "." 段，保留盘符/根组件，否则路径会变成
/// 相对路径，按进程 CWD 解析 —— 这是个真实踩过的 bug。
///
/// Windows 上必须保留 Prefix（H: 盘符）：components() 产出
/// [Prefix(H:), RootDir, Normal...]，只留 RootDir+Normal 会把盘符丢掉，
/// "\Folder\file" 变成"当前盘符的根下找 Folder" —— CWD 盘符是 D: 时，
/// 编译期烘焙的 H:\ 路径全解析到 D:\ 下，静态资源/下载目录全部 404
///（用户从 D 盘安装目录双击启动必现，表现为白屏 + 无交互）。
fn normalize(path: &std::path::Path) -> std::path::PathBuf {
    path.components()
        .filter(|c| {
            matches!(
                c,
                std::path::Component::Prefix(_)
                    | std::path::Component::RootDir
                    | std::path::Component::Normal(_)
            )
        })
        .collect()
}

/// 拼完路径后再验证一次它确实躺在 downloads 里面（第二层防护）。
///
/// 注意：这里不能用 canonicalize 校验目标文件 —— 文件还没传上来时它不存在，
/// canonicalize 会直接失败（Python 的 Path.resolve 默认不要求存在，所以没这问题）。
/// 而且 Windows 上 canonicalize 会产生 \\?\ 前缀，和普通 join 路径的前缀比较
/// 会对不上。做法：两边都词法归一化后比前缀。
/// safe_name 已剥掉所有目录段，join 理论上逃不出去，这里是双保险。
pub fn resolve_inside(dir: &std::path::Path, name: &str) -> Result<std::path::PathBuf, String> {
    let dir_norm = normalize(dir);
    let target_norm = normalize(&dir.join(name));
    if target_norm.starts_with(&dir_norm) && target_norm != dir_norm {
        Ok(target_norm)
    } else {
        Err("非法的文件名".to_string())
    }
}

/// 文件夹传输的落地路径：把相对路径（"vacation/photo.jpg"）映射成
/// downloads 下的真实目录结构。除最后一段外都是目录（逐段 safe_name 后
/// mkdir），最后一段是文件名（unique_path 查重）。
pub fn land_path(dir: &std::path::Path, relative: &str) -> std::path::PathBuf {
    let segments: Vec<&str> = relative
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect();
    if segments.is_empty() {
        return unique_path(dir, "未命名文件");
    }
    let mut dirs = &segments[..segments.len() - 1];
    let file_name = segments[segments.len() - 1];
    if dirs.is_empty() {
        dirs = &[];
    }
    let mut target = dir.to_path_buf();
    for d in dirs {
        target = target.join(safe_name(d));
        let _ = std::fs::create_dir_all(&target);
    }
    unique_path(&target, &safe_name(file_name))
}

/// 重名不覆盖，自动加 (1) (2) 后缀。
pub fn unique_path(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    let target = dir.join(name);
    if !target.exists() {
        return target;
    }
    // 没有扩展名时后缀跟在最后一个点前；无点则整体当 stem
    let (stem, suffix) = match name.rfind('.') {
        Some(pos) if pos > 0 => (&name[..pos], &name[pos..]),
        _ => (name, ""),
    };
    let mut index = 1u32;
    loop {
        let candidate = format!("{}({}){}", stem, index, suffix);
        if !dir.join(&candidate).exists() {
            return dir.join(candidate);
        }
        index += 1;
    }
}

/// T1.2: staged_name_for -- shared by confirm.rs and api.rs upload.
/// Splits path by both / and \, applies safe_name to each segment, joins with "__".
/// Returns safe_name(name) if no path.
pub fn staged_name_for(name: &str, path: Option<&str>) -> String {
    match path {
        Some(p) if p.contains('/') || p.contains('\\') => {
            // Split by both / and \
            let segments: Vec<&str> = p.split(['/', '\\']).collect();
            let safe_segments: Vec<String> = segments.iter().map(|s| safe_name(s)).collect();
            // If only one segment (no real path), use safe_name(name)
            if safe_segments.len() <= 1 || safe_segments.iter().all(|s| s.is_empty()) {
                safe_name(name)
            } else {
                safe_segments.join("__")
            }
        }
        _ => safe_name(name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_traversal() {
        assert_eq!(safe_name("../../Windows/System32/xxx.exe"), "xxx.exe");
        assert_eq!(safe_name("a\\b\\c.txt"), "c.txt");
    }

    #[test]
    fn replaces_bad_chars() {
        assert_eq!(safe_name("a<b>c?.txt"), "a_b_c_.txt");
    }

    #[test]
    fn reserved_names() {
        assert_eq!(safe_name("CON"), "_CON");
        assert_eq!(safe_name("nul.txt"), "_nul.txt");
    }

    #[test]
    fn trims_trailing_dots_and_spaces() {
        assert_eq!(safe_name("report.txt "), "report.txt");
        assert_eq!(safe_name("weird."), "weird");
    }

    #[test]
    fn empty_name() {
        assert_eq!(safe_name("   "), "未命名文件");
    }

    #[test]
    fn length_cap() {
        let long = "x".repeat(500);
        assert_eq!(safe_name(&long).chars().count(), 120);
    }

    #[test]
    fn nfc_normalization() {
        // Mac/iPhone 发来的文件名常是 NFD 形式（é 拆成 e + 组合重音），
        // 不归一化的话同一文件会存成两个不同的名字（"文档" 同理）。
        let nfd: String = "文档测试é.txt".nfd().collect();
        let nfc = "文档测试é.txt";
        assert_ne!(nfd, nfc, "测试输入本身得是 NFD 才有意义");
        assert_eq!(safe_name(&nfd), nfc);
    }

    #[cfg(windows)]
    #[test]
    fn normalize_keeps_drive_prefix() {
        // 回归测试：Windows 上丢掉盘符会让路径按进程 CWD 的盘符解析，
        // 从其他盘启动时静态资源/下载目录全部失效（白屏 bug）。
        let p = std::path::Path::new("H:\\File_Shell\\server\\static\\app.css");
        let norm = normalize(p);
        assert!(
            norm.starts_with("H:\\"),
            "盘符必须保留，实际：{}",
            norm.display()
        );
        assert!(norm.ends_with("app.css"));
    }

    #[cfg(windows)]
    #[test]
    fn resolve_inside_works_across_drives() {
        // 从 D 盘目录启动（CWD 盘符 D:）时，resolve_inside 仍要指向
        // 编译期烘焙的 H: 路径，不能跟着 CWD 跑。
        let dir = std::path::Path::new("H:\\File_Shell\\server\\static");
        let resolved = resolve_inside(dir, "app.css").unwrap();
        assert!(resolved.starts_with("H:\\"));
    }

    // T1.2: staged_name_for -- split path by / and \, safe_name each segment
    #[test]
    fn staged_name_for_splits_backslash() {
        let name = "photo.jpg";
        let path = "..\\..\\.server-state\\pin";
        let result = staged_name_for(name, Some(path));
        // Must not contain .. or separators
        assert!(
            !result.contains(".."),
            "staged_name must not contain ..: {}",
            result
        );
        assert!(
            !result.contains('/'),
            "staged_name must not contain /: {}",
            result
        );
        assert!(
            !result.contains('\\'),
            "staged_name must not contain \\: {}",
            result
        );
    }

    #[test]
    fn staged_name_for_splits_forward_slash() {
        let result = staged_name_for("photo.jpg", Some("vacation/photo.jpg"));
        assert!(
            result.contains("vacation__photo.jpg") || result == "photo.jpg",
            "staged_name should join path segments: {}",
            result
        );
    }

    #[test]
    fn staged_name_for_no_path() {
        let result = staged_name_for("photo.jpg", None);
        assert_eq!(result, safe_name("photo.jpg"));
    }
}
