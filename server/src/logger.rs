//! logger.rs — 结构化日志 + 请求追踪 + 调试模式（异步后台写线程）
//!
//! 架构：
//!   主程序 ──log()──→ mpsc channel ──→ 后台写线程 ──→ .logs/ 文件
//!
//!   主程序不因磁盘 I/O 阻塞：log() 只是往 channel 塞一条消息（O(1)），
//!   真正的文件写入由后台线程异步完成。channel 满时丢弃（日志不能拖垮主程序）。

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::{response::Response, Json};

/// 日志级别（数值越大越详细）
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Error = 0,
    Info = 1,
    Debug = 2,
}

/// 日志消息（通过 channel 传给后台线程）
struct LogMsg {
    level: Level,
    event: String,
    detail: String,
}

/// 全局日志级别
static LOG_LEVEL: Mutex<Level> = Mutex::new(Level::Info);

/// 日志通道 sender（全局，主程序通过它发日志）
static LOG_SENDER: OnceLock<mpsc::Sender<LogMsg>> = OnceLock::new();

/// 日志目录：运行时目录下 .logs/
fn log_dir() -> PathBuf {
    crate::runtime_dir().join(".logs")
}

/// 日志文件路径（按日期命名）
fn log_file() -> PathBuf {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = now.as_secs();
    let days = secs / 86400;
    let (year, month, day) = days_to_date(days);
    log_dir().join(format!("file-shell-{year:04}-{month:02}-{day:02}.log"))
}

/// 1970-01-01 起的天数 → (year, month, day)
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
///
/// 启动后台写线程，主程序通过 channel 异步发日志。
pub fn init() {
    let _ = fs::create_dir_all(log_dir());

    // 读取调试模式
    let debug = match std::env::var("FILE_SHELL_DEBUG") {
        Ok(val) => val == "1" || val == "true" || val == "yes",
        Err(_) => false,
    };
    if debug {
        *LOG_LEVEL.lock().unwrap() = Level::Debug;
    }

    // 创建 channel（无界：满了不阻塞主程序，send 失败就丢弃）
    let (tx, rx) = mpsc::channel::<LogMsg>();

    // 输出初始化日志（send 只要 &tx，不 move）
    let msg = if debug {
        LogMsg {
            level: Level::Info,
            event: "日志系统初始化".into(),
            detail: format!("调试模式已开启（FILE_SHELL_DEBUG），日志目录：{}", log_dir().display()),
        }
    } else {
        LogMsg {
            level: Level::Info,
            event: "日志系统初始化".into(),
            detail: format!("调试模式关闭，日志目录：{}", log_dir().display()),
        }
    };
    let _ = tx.send(msg);

    // 存全局 sender（tx 被 move 进 OnceLock），再 spawn 线程（rx 被 move 进闭包）
    let _ = LOG_SENDER.set(tx);
    std::thread::Builder::new()
        .name("file-shell-logger".into())
        .spawn(move || {
            writer_thread(rx, debug);
        })
        .expect("failed to spawn logger thread");
}

/// 后台写线程：持续从 channel 读消息，写文件 + stdout
fn writer_thread(rx: mpsc::Receiver<LogMsg>, _debug: bool) {
    // 打开当前日志文件（保持句柄，按天检查是否需要换文件）
    let mut current_file: Option<File> = None;
    let mut current_date: Option<(u64, u64, u64)> = None;

    for msg in rx.iter() {
        // 组装日志行
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let ts = format_unix_ts(now.as_secs());
        let level_str = match msg.level {
            Level::Error => "ERROR",
            Level::Info => "INFO ",
            Level::Debug => "DEBUG",
        };
        let line = format!("[{ts}] [{level_str}] {}: {}\n", msg.event, msg.detail);

        // stdout（同步输出，print 很快不阻塞）
        print!("{line}");
        use std::io::Write;
        let _ = std::io::stdout().flush();

        // 文件写入（检查是否需要换文件）
        let secs = now.as_secs();
        let days = secs / 86400;
        let (y, m, d) = days_to_date(days);

        if current_date != Some((y, m, d)) {
            // 日期变了，关闭旧文件，开新文件
            drop(current_file.take());
            let path = log_file();
            match OpenOptions::new().create(true).append(true).open(&path) {
                Ok(f) => {
                    current_file = Some(f);
                    current_date = Some((y, m, d));
                }
                Err(_) => {
                    // 开文件失败，跳过这条（日志不能拖垮主程序）
                    continue;
                }
            }
        }

        // 检查文件大小，超 5MB 轮转
        if let Some(ref mut file) = current_file {
            if let Ok(metadata) = file.metadata() {
                if metadata.len() > 5 * 1024 * 1024 {
                    drop(current_file.take());
                    rotate(&log_file());
                    // 重新打开
                    let path = log_file();
                    if let Ok(f) = OpenOptions::new().create(true).append(true).open(&path) {
                        current_file = Some(f);
                    }
                }
            }
        }

        // 写入
        if let Some(ref mut file) = current_file {
            let _ = file.write_all(line.as_bytes());
            let _ = file.flush();
        }
    }
}

/// 轮转：当前文件加 .old
fn rotate(path: &PathBuf) {
    let old = path.with_extension("log.old");
    if old.exists() {
        let _ = fs::remove_file(&old);
    }
    if path.exists() {
        let _ = fs::rename(path, &old);
    }
}

/// Unix 时间戳 → 可读时间（本地时区，chrono Local）
fn format_unix_ts(secs: u64) -> String {
    use chrono::{TimeZone, Utc};
    let dt = Utc.timestamp_opt(secs as i64, 0).single().unwrap_or_else(|| Utc.with_ymd_and_hms(1970, 1, 1, 0, 0, 0).unwrap());
    let local = dt.with_timezone(&chrono::Local);
    local.format("%Y-%m-%d %H:%M:%S").to_string()
}

/// 发一条日志（非阻塞：往 channel 塞消息，塞不进就丢弃）
pub fn log(level: Level, event: &str, detail: &str) {
    if level > *LOG_LEVEL.lock().unwrap() {
        return;
    }
    if let Some(sender) = LOG_SENDER.get() {
        let msg = LogMsg {
            level,
            event: event.to_string(),
            detail: detail.to_string(),
        };
        // channel 满时 send 返回 Err —— 丢弃这条日志，不阻塞主程序
        let _ = sender.send(msg);
    }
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

/// 全局错误日志
pub fn log_error(context: &str, error: &str) {
    log(Level::Error, context, error);
}

/// 读取当前日志文件末尾 N 行（控制台面板用）。
pub fn get_recent_logs(max_lines: usize) -> (Vec<String>, usize) {
    let path = log_file();
    if !path.is_file() {
        return (Vec::new(), 0);
    }
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(_) => return (Vec::new(), 0),
    };
    let total = text.lines().count();
    let lines: Vec<String> = text
        .lines()
        .skip(total.saturating_sub(max_lines))
        .map(|l| l.to_string())
        .collect();
    (lines, total)
}

/// /api/logs 接口：返回最近 200 行日志 + 总行数（前端轮询用）。
pub async fn api_logs() -> Json<serde_json::Value> {
    let (lines, total) = get_recent_logs(200);
    Json(serde_json::json!({
        "lines": lines,
        "total": total,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_date_conversion() {
        assert_eq!(days_to_date(0), (1970, 1, 1));
        assert_eq!(days_to_date(365), (1971, 1, 1));
    }

    #[test]
    fn test_is_leap() {
        assert!(is_leap(2024));
        assert!(!is_leap(2025));
        assert!(is_leap(2000));
        assert!(!is_leap(1900));
    }

    #[test]
    fn test_log_levels() {
        // log() 在测试环境不应 panic
        log(Level::Debug, "test", "debug message");
        log(Level::Info, "test", "info message");
        log(Level::Error, "test", "error message");
    }
}
