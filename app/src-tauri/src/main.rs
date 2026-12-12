//! main.rs — File Shell Tauri 桌面壳（薄壳）
//!
//! 逻辑全在 lib.rs（run() 里）：桌面/Android 共用同一入口，
//! 桌面端 main 调 run()，Android 工程（gen/android）也调 run()。
//! 与 server 端"main.rs 薄壳 + lib.rs 引擎"的设计保持一致。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    file_shell_app_lib::run();
}
