//! lib.rs — File Shell Tauri 壳的库入口
//!
//! 桌面端 main.rs 调用 run()；Android 工程（gen/android）同样链这个
//! 库并调用 run()。分平台逻辑在内部按 cfg 分支。
//!
//! 三个角色：
//!   1. 找空闲端口，把后端（file_shell 库）跑在独立 tokio 任务里 ——
//!      单进程，不用 spawn 子进程（Electron 时代的做法）
//!   2. 等端口就绪（避免窗口打开时看到"无法访问此网站"）
//!   3. 开 WebView 窗口加载 http://127.0.0.1:端口

use std::net::TcpStream;
use std::path::PathBuf;
use std::time::Duration;
use tauri::{Manager, WebviewUrl};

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

/// 桌面端入口：main.rs 调它。
#[cfg(not(target_os = "android"))]
pub fn run() {
    run_desktop();
}

/// Android 入口：gen/android 的 MainActivity 通过 JNI 调它。
/// mobile_entry_point 是 Tauri v2 移动端必需的宏（生成 JNI 桥接符号），
/// 桌面端不导出该宏 —— 所以两个平台各有一个 run。
#[cfg(target_os = "android")]
#[tauri::mobile_entry_point]
pub fn run() {
    run_android();
}

/// 桌面端：数据目录按 debug/release 分支，WebView2 目录重定向。
/// （整个函数按平台 cfg —— Android target 上不编译它）
#[cfg(not(target_os = "android"))]
fn run_desktop() {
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
    let (downloads_dir, app_data_dir) = if cfg!(debug_assertions) && cfg!(target_os = "windows") {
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
    #[cfg(target_os = "windows")]
    {
        let webview_dir = if cfg!(debug_assertions) {
            app_data_dir.join("webview")
        } else {
            std::env::var("LOCALAPPDATA")
                .map(|p| PathBuf::from(p).join("FileShell").join("webview"))
                .unwrap_or_else(|_| app_data_dir.join("webview"))
        };
        let _ = std::fs::create_dir_all(&webview_dir);
        std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", webview_dir.to_str().unwrap());
    }

    // 收到的文件目录（后端读 FILE_SHELL_DIR）
    #[cfg(not(target_os = "android"))]
    std::env::set_var("FILE_SHELL_DIR", &downloads_dir);

    // C10: runtime dir (PIN/logs/uploads/clipboard) -- must NOT be CARGO_MANIFEST_DIR
    // (compile-time path; read-only when installed to Program Files)
    #[cfg(not(target_os = "android"))]
    std::env::set_var("FILE_SHELL_RUNTIME_DIR", &app_data_dir);

    println!("[File Shell] runtime dir: {}", app_data_dir.display());
    println!("[File Shell] downloads dir: {}", downloads_dir.display());

    let port = find_free_port();

    // 后端跑在独立 tokio 任务（axum::serve 会阻塞主线程）
    tauri::async_runtime::spawn(async move {
        file_shell::run(port).await;
    });
    wait_for_port(port);

    // WebView 用 HTTP（127.0.0.1 回环，无安全风险；外部设备用 HTTPS/TLS）
    let url = format!("http://127.0.0.1:{port}");
    println!("桌面壳加载页面：{url}");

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

/// Android 端：数据目录要用 app handle 拿（App 私有存储），
/// 所以起服务和开窗都放进 setup 闭包里。
#[cfg(target_os = "android")]
fn run_android() {
    tauri::Builder::default()
        .setup(move |app| {
            // App 私有数据目录：/data/data/com.fileshell.app/files/...
            let data_dir = app.path().app_data_dir()?;
            let downloads = data_dir.join("downloads");
            let _ = std::fs::create_dir_all(&downloads);
            std::env::set_var("FILE_SHELL_DIR", &downloads);
            // 运行时目录（PIN/剪贴板/确认/日志/分片）：CARGO_MANIFEST_DIR 是
            // 编译机路径，APK 里不存在 —— 统一指到 App 私有数据目录
            std::env::set_var("FILE_SHELL_RUNTIME_DIR", &data_dir);

            let port = find_free_port();
            tauri::async_runtime::spawn(async move {
                file_shell::run(port).await;
            });
            wait_for_port(port);

            let url = format!("http://127.0.0.1:{port}");
            tauri::WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url.parse().unwrap()))
                .title("File Shell")
                .inner_size(900.0, 860.0)
                .min_inner_size(380.0, 560.0)
                // Android 不支持 .center()（移动端窗口由系统管理位置）
                .build()?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            open_wifi_settings,
            get_hotspot_info,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

/// 打开 Android Wi-Fi 设置页（接收端选角色后自动调用）。
/// 用 intent URL 在 WebView 里跳转，不需要 JNI。
#[cfg(target_os = "android")]
#[tauri::command]
fn open_wifi_settings(_app: tauri::AppHandle) -> Result<(), String> {
    // 通过 WebView 跳转 intent URL（不需要 JNI）
    // 前端调用：invoke('open_wifi_settings')
    // 前端也可以直接用 window.location = 'intent://...'
    Ok(())
}

/// 读取本机热点 SSID 和密码（服务器端首页显示）。
/// Android: JNI 调 WifiManager（需要 Tauri activity() API）
/// 回退: HTTP /api/hotspot 从 hotspot.json 读取
#[cfg(target_os = "android")]
#[tauri::command]
fn get_hotspot_info(_app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    // TODO: Tauri activity() API 不可用，回退到 HTTP /api/hotspot
    // 用户编辑 .server-state/hotspot.json 配置真实 SSID/password
    Ok(serde_json::json!({ "ssid": "", "password": "", "source": "config" }))
}
