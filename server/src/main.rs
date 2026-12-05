//! main.rs — CLI 入口（命令行直接跑后端用）。
//!
//! 桌面壳（Tauri）不走这里：它链的是 lib.rs 里的 file_shell::run()。

#[tokio::main]
async fn main() {
    let port = match std::env::var("FILE_SHELL_PORT") {
        Ok(v) => v.parse::<u16>().unwrap_or_else(|_| {
            eprintln!("FILE_SHELL_PORT 不是合法端口：{v}");
            std::process::exit(1);
        }),
        Err(_) => file_shell::pick_port(file_shell::DEFAULT_PORT).unwrap_or_else(|| {
            eprintln!(
                "在 {}~{} 范围内找不到可用端口",
                file_shell::DEFAULT_PORT,
                file_shell::DEFAULT_PORT + 30
            );
            std::process::exit(1);
        }),
    };
    file_shell::run(port).await;
}
