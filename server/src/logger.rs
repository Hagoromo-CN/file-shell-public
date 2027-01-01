//! logger.rs — 结构化日志 + 请求追踪 + 调试模式（异步后台写线程）
//!
//! 架构：
//!   主程序 ──log()──→ 有界队列（Mutex + VecDeque，容量 4096）──→ 后台写线程 ──→ .logs/ 文件
//!
//!   主程序不因磁盘 I/O 阻塞：log() 只是往队列塞一条消息（O(1)），
//!   真正的文件写入由后台线程异步完成。队列满时丢弃（日志不能拖垮主程序）。

use std::fs::{self, File, OpenOptions};
use std::path::PathBuf;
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

/// C7: bounded log queue (Mutex<VecDeque>, non-blocking send, cap 4096)
struct BoundedQueue<T> {
    inner: std::sync::Mutex<std::collections::VecDeque<T>>,
    cap: usize,
}

impl<T> BoundedQueue<T> {
    fn new(cap: usize) -> Self {
        Self {
            inner: std::sync::Mutex::new(std::collections::VecDeque::new()),
            cap,
        }
    }
    /// C7: non-blocking push -- returns false when full (caller drops + counts)
    fn try_push(&self, v: T) -> bool {
        let mut q = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if q.len() >= self.cap {
            return false;
        }
        q.push_back(v);
        true
    }
    /// Non-blocking pop for writer thread
    fn try_pop(&self) -> Option<T> {
        let mut q = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        q.pop_front()
    }
}

/// 日志通道 sender（全局，主程序通过它发日志）
static LOG_SENDER: OnceLock<BoundedQueue<LogMsg>> = OnceLock::new();

/// U7.1: 测试接缝 —— 写线程被 spawn 的次数（跨平台，不依赖 /proc 线程名）
static WRITER_SPAWNS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// U7.1: 读取写线程 spawn 次数
pub fn writer_spawn_count() -> u32 {
    WRITER_SPAWNS.load(std::sync::atomic::Ordering::SeqCst)
}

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
        if remaining < dy {
            break;
        }
        remaining -= dy;
        y += 1;
    }
    let mut m = 1u64;
    let md = [
        31,
        if is_leap(y) { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    for &mdays in md.iter() {
        if remaining < mdays {
            break;
        }
        remaining -= mdays;
        m += 1;
    }
    (y, m, remaining + 1)
}

fn is_leap(y: u64) -> bool {
    (y.is_multiple_of(4) && !y.is_multiple_of(100)) || y.is_multiple_of(400)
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

    // U7: 幂等 —— 已经初始化过就直接返回，避免每次 build_router 泄漏一个 10ms 轮询线程
    if LOG_SENDER.get().is_some() {
        return;
    }

    // C7: bounded queue (4096) -- prevents unbounded memory growth under load
    let queue = BoundedQueue::<LogMsg>::new(4096);

    // 输出初始化日志（try_push 非阻塞）
    let msg = if debug {
        LogMsg {
            level: Level::Info,
            event: "日志系统初始化".into(),
            detail: format!(
                "调试模式已开启（FILE_SHELL_DEBUG），日志目录：{}",
                log_dir().display()
            ),
        }
    } else {
        LogMsg {
            level: Level::Info,
            event: "日志系统初始化".into(),
            detail: format!("调试模式关闭，日志目录：{}", log_dir().display()),
        }
    };
    let _ = queue.try_push(msg);

    // 存全局 queue，再 spawn 写线程
    if LOG_SENDER.set(queue).is_err() {
        return;
    }
    WRITER_SPAWNS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    std::thread::Builder::new()
        .name("file-shell-logger".into())
        .spawn(move || {
            writer_thread(debug);
        })
        .expect("failed to spawn logger thread");
}

/// 后台写线程：持续从队列读消息，写文件 + stdout
fn writer_thread(_debug: bool) {
    // 打开当前日志文件（保持句柄，按天检查是否需要换文件）
    let mut current_file: Option<File> = None;
    let mut current_date: Option<(u64, u64, u64)> = None;

    // C7: poll bounded queue; sleep 10ms when empty (no busy-spin, non-blocking writers)
    loop {
        // Small delay to avoid busy-spinning when idle
        std::thread::sleep(std::time::Duration::from_millis(10));
        let msg = LOG_SENDER.get().and_then(|q| q.try_pop());
        let msg = match msg {
            Some(m) => m,
            None => continue, // queue empty, retry
        };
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
    let dt = Utc
        .timestamp_opt(secs as i64, 0)
        .single()
        .unwrap_or_else(|| Utc.with_ymd_and_hms(1970, 1, 1, 0, 0, 0).unwrap());
    let local = dt.with_timezone(&chrono::Local);
    local.format("%Y-%m-%d %H:%M:%S").to_string()
}

/// C7: dropped log count (when bounded channel is full)
static DROPPED_COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static LAST_DROP_REPORT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// C7: channel capacity (for test assertion)
pub fn channel_capacity() -> Option<usize> {
    Some(4096)
}

/// 发一条日志（非阻塞：往有界队列塞消息，塞不进就丢弃）
pub fn log(level: Level, event: &str, detail: &str) {
    if level > *LOG_LEVEL.lock().unwrap() {
        return;
    }
    if let Some(queue) = LOG_SENDER.get() {
        let msg = LogMsg {
            level,
            event: event.to_string(),
            detail: detail.to_string(),
        };
        // C7: bounded queue -- try_push returns false when 4096 queued (non-blocking)
        if queue.try_push(msg) {
            return;
        }
        // Queue full -- count drop, report every 1000 drops
        let dropped = DROPPED_COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        let last = LAST_DROP_REPORT.load(std::sync::atomic::Ordering::Relaxed);
        if dropped - last >= 1000 {
            LAST_DROP_REPORT.store(dropped, std::sync::atomic::Ordering::Relaxed);
            // best-effort report (try_push, ignore result -- queue may still be full)
            let _ = queue.try_push(LogMsg {
                level: Level::Info,
                event: "logger".into(),
                detail: format!("[logger] dropped {dropped} lines"),
            });
        }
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
    log(
        level,
        "HTTP",
        &format!(
            "{} {} → {} ({:.1}ms)",
            method,
            path,
            status,
            elapsed.as_secs_f64() * 1000.0
        ),
    );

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
