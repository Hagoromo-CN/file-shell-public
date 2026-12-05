//! main.rs — File Shell Tauri 桌面壳
//!
//! 三个角色：
//!   1. 找空闲端口，把后端（file_shell 库）跑在独立 tokio 任务里 ——
//!      单进程，不用 spawn 子进程（Electron 时代的做法）
//!   2. 等端口就绪（避免窗口打开时看到"无法访问此网站"）
//!   3. 开 WebView 窗口加载 http://127.0.0.1:端口
//!
//! 为什么选 Tauri 不选 Electron：Electron 自带 Chromium（~150MB），
//! 且本机渲染合成层卡死（纯黑屏，data: URL 都画不出来）；Tauri 用
//! 系统 WebView2，本机实测渲染正常，体积小一个数量级。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::net::TcpStream;
use std::path::PathBuf;
use std::time::Duration;
use tauri::WebviewUrl;

/// 找一个空闲端口。让操作系统分配（端口 0）最可靠，不会撞车。
fn find_free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("绑定临时探测端口失败");
    listener.local_addr().unwrap().port()
}

/// 轮询等待端口真的能连上。
/// spawn 只代表"任务提交了"，后端起监听有几毫秒~几秒的空档
///（要建目录、清残留会话），不等就绪就开窗用户会看到加载失败。
fn wait_for_port(port: u16) {
    for _ in 0..120 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    eprintln!("后端在 30 秒内没有就绪，放弃开窗");
}

fn main() {
    let project_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();

    // 数据目录策略：
    //   debug 构建（开发）→ 项目内 downloads / .app-data（源码树，方便）
    //   release 构建（安装包）→ 用户数据目录 %APPDATA%\FileShell
    //     （安装目录只读，不能往里写用户数据；也实现"卸载不丢数据"）
    let (downloads_dir, app_data_dir) = if cfg!(debug_assertions) {
        (project_root.join("downloads"), project_root.join(".app-data"))
    } else {
        // 命名空间到 FileShell 子目录，避免和别的应用的 Roaming 数据混在一起
        let base = std::env::var("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| project_root.join(".app-data"));
        (
            base.join("FileShell").join("downloads"),
            base.join("FileShell").join("appdata"),
        )
    };

    // WebView2 用户数据目录重定向到项目/用户目录（C 盘零残留规则，
    // release 下是 %LOCALAPPDATA%\FileShell\webview）
    let webview_dir = if cfg!(debug_assertions) {
        app_data_dir.join("webview")
    } else {
        std::env::var("LOCALAPPDATA")
            .map(|p| PathBuf::from(p).join("FileShell").join("webview"))
            .unwrap_or_else(|_| app_data_dir.join("webview"))
    };
    let _ = std::fs::create_dir_all(&webview_dir);
    std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", webview_dir.to_str().unwrap());

    // 收到的文件目录（后端读 FILE_SHELL_DIR）
    std::env::set_var("FILE_SHELL_DIR", &downloads_dir);

    let port = find_free_port();

    // 后端跑在独立 tokio 任务（axum::serve 会阻塞主线程）
    tauri::async_runtime::spawn(async move {
        file_shell::run(port).await;
    });
    wait_for_port(port);

    let url = format!("http://127.0.0.1:{port}");
    println!("桌面壳加载页面：{url}");

    // 注意：Tauri v2 里 Builder::build() 只构建 App，【不跑事件循环】——
    // 必须用 Builder::run(context)（= build + App::run），否则 main 返回
    // 进程直接退出、窗口一闪而过（这是实测踩过的坑）。
    tauri::Builder::default()
        .setup(move |app| {
            tauri::WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url.parse().unwrap()))
                .title("File Shell")
                .inner_size(900.0, 860.0)
                .min_inner_size(380.0, 560.0)
                .center()
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
