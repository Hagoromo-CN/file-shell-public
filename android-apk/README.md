# File Shell 安卓版（APK 安装版）

Tauri v2 原生 Android APK 路线：**一个 APK 文件装完即用**，不需要 Termux。

## 构建产物（实测成功）

- `gen/android/app/build/outputs/apk/universal/release/app-universal-release-unsigned.apk`
  —— universal APK（50.6MB，兼容 arm64 / x86_64 / armv7 所有主流安卓机）
- `gen/android/app/build/outputs/bundle/universalRelease/app-universal-release.aab`
  —— AAB（16.7MB，Google Play 上架用）

产物已拷一份到本目录：`FileShell_0.12.4_universal.apk`（**已签名**——
自签 keystore，CN=File Shell；签名流程见下）。

## 签名流程（Tauri 构建出的是 unsigned APK，手机装不上）

```powershell
# 1. 生成 keystore（一次性，已存在就跳过）
keytool -genkey -v -keystore fileshell.keystore -alias fileshell `
  -keyalg RSA -keysize 2048 -validity 10000 `
  -storepass fileshell -keypass fileshell `
  -dname "CN=File Shell, OU=Dev, O=FileShell, L=NA, ST=NA, C=CN"

# 2. zipalign（4 字节对齐，apksigner 要求）
zipalign -p -f 4 app-universal-release-unsigned.apk aligned.apk

# 3. 签名
apksigner sign --ks fileshell.keystore --ks-key-alias fileshell `
  --ks-pass pass:fileshell --out FileShell_0.12.4_signed.apk aligned.apk

# 4. 验证
apksigner verify --print-certs FileShell_0.12.4_signed.apk
```

keystore 备份在 `H:\File_Shell\.apk-sign\fileshell.keystore`（密码 `fileshell`），
重新构建后按上面四步签名即可。正式分发建议换正式购买的证书。

## 明文 HTTP 修复（ERR_CLEARTEXT_NOT_PERMITTED）

release 构建默认禁止明文 HTTP（debug 才放行）——WebView 壳加载
`http://127.0.0.1:<port>` 会被系统拦截，页面报"网页无法打开：
net::ERR_CLEARTEXT_NOT_PERMITTED"。

修复：`gen/android/app/build.gradle.kts` 的 release 块加

```kotlin
manifestPlaceholders["usesCleartextTraffic"] = "true"
```

gen/android 是 init 生成的（gitignore），重新 init 会覆盖手工修改——
用本目录的 `apply-android-fixes.ps1` 重新打补丁：

```powershell
powershell -File android-apk/apply-android-fixes.ps1
```

## 如何重新构建

前置工具链（一次性，约 4GB，全部放项目目录、C 盘零残留）：

| 工具 | 位置 |
|---|---|
| JDK 17 | `.android-jdk/jdk-17.0.21.1+2` |
| Android SDK（platform-34 + build-tools 34 + NDK 27.2.12479018） | `.android-sdk/`（NDK 在 `.android-sdk/ndk/27.2.12479018`） |
| Rust Android targets | `rustup target add aarch64-linux-android i686-linux-android x86_64-linux-android` |

构建命令（在 `app/src-tauri/` 下）：

```powershell
$env:JAVA_HOME = 'H:\File_Shell\.android-jdk\jdk-17.0.21.1+2'
$env:ANDROID_HOME = 'H:\File_Shell\.android-sdk'
$env:ANDROID_SDK_ROOT = $env:ANDROID_HOME
$env:ANDROID_NDK_HOME = 'H:\File_Shell\.android-sdk\ndk\27.2.12479018'
$env:ANDROID_NDK_ROOT = $env:ANDROID_NDK_HOME
npx tauri android init   # 首次：生成 gen/android 工程
powershell -File ../android-apk/apply-android-fixes.ps1   # 打明文 HTTP 补丁
npx tauri android build # 产出 APK
```

> 注：NDK 必须放在 `<sdk>/ndk/<version>` 规范位置（Tauri 校验路径），
> 且 `tauri android init` 需 `--ci` 或交互确认安装组件。

## 架构说明

- **WebView 壳**：APK 内置系统 WebView，加载 `http://127.0.0.1:<port>`
  —— 与桌面版同一套前端（index.html / app.css / app.js）
- **后端**：Rust 库（file_shell）交叉编译进 APK 的 `.so`，单进程运行
  —— 与桌面版同一套后端，axum 服务器跑在独立 tokio 任务
- **数据目录**：安卓上由 Tauri 的 `app_data_dir` 管理
  （`/data/data/com.fileshell.app/files/...`），收到的文件落地在 App 的
  私有存储；Android 11+ 的 MANAGE_EXTERNAL_STORAGE 方案未启用（MVP 保持
  最小权限）
- **端口**：沿用桌面版逻辑（find_free_port + 等待就绪后开窗）

## 与 Termux 版的取舍

| | APK 版 | Termux 版 |
|---|---|---|
| 用户门槛 | 装 APK 即用（最低） | 需装 Termux + 编译（首次 5~15 分钟） |
| 构建门槛 | 需 JDK+SDK+NDK 工具链（构建机一次性） | 零工具链 |
| 后台保活 | App 前台保活好；后台受 Doze 限制 | Termux 前台保活好；切后台同理 |
| 文件管理器可见性 | App 私有存储，需"分享"导出 | 共享存储，直观可见 |

两条路线后端代码完全相同（纯 Rust 跨平台），前端完全相同（WebView 加载
同一套页面），随便哪条先发布都不影响另一条。
