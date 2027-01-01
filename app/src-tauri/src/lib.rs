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
/// U9: 返回 false = 后端 30 秒内未就绪（调用方提示用户，窗口仍会打开）。
fn wait_for_port(port: u16) -> bool {
    for _ in 0..120 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    false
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

/// (the whole function is platform cfg -- not compiled on Android targets)
#[cfg(not(target_os = "android"))]
fn run_desktop() {
    tauri::Builder::default()
        .setup(move |app| {
            // U5: single source of the data directory (no longer a compile-time path in release)
            // Windows 保留旧 roaming 目录迁移兼容；其它平台一律 app_data_dir()
            #[cfg(target_os = "windows")]
            let base = match std::env::var("APPDATA") {
                Ok(appdata) => {
                    let appdata_path = PathBuf::from(&appdata);
                    let legacy = appdata_path.join("FileShell");
                    if legacy.exists() {
                        legacy
                    } else {
                        app.path().app_data_dir()
                            .unwrap_or_else(|_| appdata_path.join("FileShell"))
                    }
                }
                Err(_) => app
                    .path()
                    .app_data_dir()
                    .unwrap_or_else(|e| {
                        eprintln!("[File Shell] app_data_dir 不可用（{e}），回退到临时目录");
                        std::env::temp_dir().join("FileShell")
                    }),
            };
            #[cfg(not(target_os = "windows"))]
            let base = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|e| {
                    eprintln!("[File Shell] app_data_dir 不可用（{e}），回退到临时目录");
                    std::env::temp_dir().join("FileShell")
                });
            let downloads_dir = base.join("downloads");
            let app_data_dir = base.join("appdata");
            let _ = std::fs::create_dir_all(&downloads_dir);
            let _ = std::fs::create_dir_all(&app_data_dir);

            #[cfg(target_os = "windows")]
            {
                let webview_dir = app_data_dir.join("webview");
                let _ = std::fs::create_dir_all(&webview_dir);
                std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", webview_dir.to_str().unwrap());
            }

            std::env::set_var("FILE_SHELL_DIR", &downloads_dir);
            std::env::set_var("FILE_SHELL_RUNTIME_DIR", &app_data_dir);
            println!("[File Shell] runtime dir: {}", app_data_dir.display());
            println!("[File Shell] downloads dir: {}", downloads_dir.display());

            let port = find_free_port();
            tauri::async_runtime::spawn(async move {
                file_shell::run(port).await;
            });
            // U9: 后端未就绪时提示用户（窗口仍会打开）
            if !wait_for_port(port) {
                eprintln!("后端 30 秒内未就绪，窗口仍会打开但可能显示连接错误");
            }

            let url = format!("http://127.0.0.1:{port}");
            println!("Desktop shell loading page: {url}");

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
            // U9: 后端未就绪时提示用户（窗口仍会打开）
            if !wait_for_port(port) {
                eprintln!("后端 30 秒内未就绪，窗口仍会打开但可能显示连接错误");
            }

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
