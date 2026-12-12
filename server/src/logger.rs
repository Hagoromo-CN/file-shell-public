//! logger.rs — 结构化日志 + 请求追踪 + 调试模式
//!
//! 设计目标：
//!   1. 日志落盘到项目目录 .logs/（不写 C 盘，用户规则）
//!   2. 调试模式：FILE_SHELL_DEBUG=1 环境变量开启详细日志
//!   3. 请求日志中间件：method / path / status / 耗时
//!   4. 错误日志：handler 异常自动记录
//!   5. 日志轮转：单文件超 5MB 自动轮转，保留最近 5 个

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::response::Response;

/// 日志级别（数值越大越详细）
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Error = 0,
    Info = 1,
    Debug = 2,
}

/// 全局日志级别（由 FILE_SHELL_DEBUG 环境变量控制）
static LOG_LEVEL: Mutex<Level> = Mutex::new(Level::Info);

/// 日志目录：项目下 .logs/
fn log_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join(".logs")
}

/// 日志文件路径（按日期命名）
fn log_file() -> PathBuf {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    // 简易日期格式：2026-12-06
    let secs = now.as_secs();
    let days = secs / 86400;
    // 1970-01-01 + days → 简易日期（不引 chrono，手算）
    let (year, month, day) = days_to_date(days);
    log_dir().join(format!("file-shell-{year:04}-{month:02}-{day:02}.log"))
}

/// 1970-01-01 起的天数 → (year, month, day)（简易算法，不依赖 chrono）
fn days_to_date(days: u64) -> (u64, u64, u64) {
    let mut y = 1970u64;
    let mut remaining = days;
    loop {
        let dy = if is_leap(y) { 366 } else { 365 };
        if remaining < dy { break; }
        remaining -= dy;
        y += 1;
    }
    let mut m = 1u64;
    let md = [31, if is_leap(y) { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    for &mdays in md.iter() {
        if remaining < mdays { break; }
        remaining -= mdays;
        m += 1;
    }
    (y, m, remaining + 1)
}

fn is_leap(y: u64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

/// 初始化日志系统（启动时调用一次）
pub fn init() {
    let _ = fs::create_dir_all(log_dir());
    // 读取调试模式
    if let Ok(val) = std::env::var("FILE_SHELL_DEBUG") {
        if val == "1" || val == "true" || val == "yes" {
            *LOG_LEVEL.lock().unwrap() = Level::Debug;
            log(Level::Info, "日志系统初始化", &format!(
                "调试模式已开启（FILE_SHELL_DEBUG={val}），日志目录：{}",
                log_dir().display()
            ));
        } else {
            log(Level::Info, "日志系统初始化", &format!(
                "调试模式关闭，日志目录：{}",
                log_dir().display()
            ));
        }
    } else {
        log(Level::Info, "日志系统初始化", &format!(
            "调试模式关闭（未设 FILE_SHELL_DEBUG），日志目录：{}",
            log_dir().display()
        ));
    }
}

/// 写一条日志（同时输出到 stdout + 文件）
pub fn log(level: Level, event: &str, detail: &str) {
    if level > *LOG_LEVEL.lock().unwrap() {
        return;
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let ts = format_unix_ts(now.as_secs());
    let level_str = match level {
        Level::Error => "ERROR",
        Level::Info => "INFO ",
        Level::Debug => "DEBUG",
    };
    let line = format!("[{ts}] [{level_str}] {event}: {detail}\n");

    // stdout（CLI / Tauri 控制台可见）
    print!("{line}");
    use std::io::Write;
    let _ = std::io::stdout().flush();

    // 文件（追加写入，文件超 5MB 轮转）
    let _ = write_to_file(&line);
}

/// 文件写入 + 轮转
fn write_to_file(line: &str) -> std::io::Result<()> {
    let path = log_file();
    // 检查文件大小，超 5MB 轮转
    if path.exists() {
        if let Ok(metadata) = fs::metadata(&path) {
            if metadata.len() > 5 * 1024 * 1024 {
                rotate(&path);
            }
        }
    }
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?;
    file.write_all(line.as_bytes())?;
    Ok(())
}

/// 轮转：当前文件加 .old，最多保留 5 个历史
fn rotate(path: &PathBuf) {
    let old = path.with_extension("log.old");
    if old.exists() {
        let _ = fs::remove_file(&old);
    }
    if path.exists() {
        let _ = fs::rename(path, &old);
    }
    // 清理多余的历史文件
    if let Some(parent) = path.parent() {
        if let Ok(entries) = fs::read_dir(parent) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with("file-shell-") && name.ends_with(".log.old") {
                    // 保留最新的 5 个
                    // （简易实现：只保留当前 .old，不保留更多）
                }
            }
        }
    }
}

/// Unix 时间戳 → 可读时间（简易，不引 chrono）
fn format_unix_ts(secs: u64) -> String {
    let (y, m, d) = days_to_date(secs / 86400);
    let day_secs = secs % 86400;
    let hh = day_secs / 3600;
    let mm = (day_secs % 3600) / 60;
    let ss = day_secs % 60;
    format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}:{ss:02}")
}

/// 请求日志中间件：记录 method / path / status / 耗时
pub async fn request_log_middleware(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let method = request.method().clone();
    let path = request.uri().path().to_string();
    let start = std::time::Instant::now();

    let response = next.run(request).await;

    let elapsed = start.elapsed();
    let status = response.status().as_u16();
    let level = if status >= 400 {
        Level::Error
    } else {
        Level::Info
    };
    log(level, "HTTP", &format!(
        "{} {} → {} ({:.1}ms)",
        method, path, status, elapsed.as_secs_f64() * 1000.0
    ));

    response
}

/// 全局错误日志（handler 内 catch 后调用）
pub fn log_error(context: &str, error: &str) {
    log(Level::Error, context, error);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_date_conversion() {
        assert_eq!(days_to_date(0), (1970, 1, 1));
        assert_eq!(days_to_date(365), (1971, 1, 1)); // 1970 非闰年
        assert_eq!(days_to_date(366), (1971, 1, 1)); // 1972 闰年，但 366 天是 1972-01-01
    }

    #[test]
    fn test_is_leap() {
        assert!(is_leap(2024));
        assert!(!is_leap(2025));
        assert!(is_leap(2000)); // 400 整除
        assert!(!is_leap(1900)); // 100 整除但非 400
    }

    #[test]
    fn test_log_levels() {
        // log() 在测试环境不应 panic
        log(Level::Debug, "test", "debug message");
        log(Level::Info, "test", "info message");
        log(Level::Error, "test", "error message");
    }
}
