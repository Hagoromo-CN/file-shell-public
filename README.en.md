# 📁 File Shell

**Cross-Device File Transfer over LAN** · `v1.0.0` (preview)

🔒 **Zero-install file & text sharing between any two devices on your own hotspot.**

Device A runs File Shell (installer or portable binary). Device B just opens
a browser — no app, no account, no cloud. Everything stays on your LAN. 🌐

Supported: **Windows · macOS · Linux** (desktop) · **Android · iOS** (browser receiver)

---

## 🎯 Design Goals

| Goal | How |
|---|---|
| 📱 Zero-install receiver | Pure web frontend — any modern browser |
| 🔒 No external dependencies | Hotspot LAN only, never touches the internet |
| 📦 Reliable large-file transfer | Chunked channel + resume + integrity checks |
| 🛡️ Controlled access | PIN gate + receiver confirmation |
| 💻 Cross-platform distribution | Single Rust binary + NSIS installer |

## ✨ Features

- 🔐 **PIN gate** — every data endpoint requires a 6-digit PIN (`x-pin` header); the server PIN persists across restarts so you can share it verbally
- 📷 **QR code direct-connect** — hand-written pure-JS encoder (byte mode / ECC-L / versions 1–10); scan, done — no typing IPs
- ♻️ **Resumable uploads** — files ≥8MB go through a 2MB chunk channel; chunks land on disk independently, progress is queryable, and refreshes or reconnects skip what's already arrived; failed chunks retry automatically
- ✅ **Receiver confirmation** — senders register a manifest first; data sits in a staging area until the receiver accepts it — strangers on your network can't dump files into your folder
- 🔏 **SHA-256 integrity** — sender computes a streaming hash, the server re-verifies on confirm; corrupted files are rejected and reported
- 📂 **Folder transfer** — pick a whole directory, structure preserved on the other side
- 📋 **Clipboard text** — send text (≤64KB), receiver polls and gets a card
- 🎚️ **Range downloads** — 206 Partial Content for iOS Safari streaming
- 🔔 **Completion notifications** — in-app toast + system notification (auto-fallback when unavailable) + title flashing while in background
- 🌊 **Streaming I/O** — upload / download / stitch are all chunked; a 4GB file uses ~1MB of memory
- 🏠 **100% local assets** — CSS / JS / QR / hashing all generated locally; works with zero internet (hotspot scenarios)

## 🏛️ Architecture

```
        ┌──────────────────────┐          ┌──────────────────────┐
        │  Device A (server)   │          │  Device B (client)   │
        │                      │          │                      │
        │  Rust + axum         │  ◄─────► │  Browser 🌐          │
        │  - serves the page   │   HTTP   │  - scan QR or type IP│
        │  - receives files     │          │  - upload files      │
        │  - sends files        │          │  - download files    │
        └──────────────────────┘          └──────────────────────┘
              Tauri desktop shell (optional)     Nothing to install 🎉
```

| Layer | Choice | Why |
|---|---|---|
| 🦀 Backend | **Rust + axum + tokio** | One binary, embeddable in Tauri — desktop & mobile share the same code |
| 🌐 Frontend | Vanilla JS (zero deps) | XHR upload progress, canvas QR, streaming hash, localStorage sessions |
| 🪟 Desktop shell | **Tauri 2** | System WebView (WebView2 / WKWebView / WebKitGTK) — no bundled Chromium |
| 💿 Installer | NSIS (Windows) | currentUser mode (no admin) + auto WebView2 bootstrapper |

## 🛡️ Security Model

| Mechanism | Details |
|---|---|
| 🔐 PIN gate | All data endpoints require `x-pin`; wrong or missing → 403. Only `/api/info` & `/api/pin` stay open for onboarding |
| ✅ Receiver confirmation | Unregistered uploads → 400; commit before confirmation → 403 |
| 🚫 Path-traversal safe | `safe_name()` strips dirs / filters chars / Windows reserved names / NFC normalize; `resolve_inside()` second lexical check |
| 🔏 Integrity | SHA-256 computed by sender, re-verified server-side; corrupted files rejected |
| 🆔 Session whitelist | Chunk & request IDs limited to hex + hyphens — no traversal via IDs |

## 🌐 HTTP API

All endpoints except `/api/info` & `/api/pin` require the `x-pin` header.

| Method | Path | Description |
|---|---|---|
| 📄 GET | `/` | Frontend page |
| 🎨 GET | `/static/{path}` | Static assets (css / js) |
| ℹ️ GET | `/api/info` | Host info (name / port / URLs / download dir) |
| 🔑 GET | `/api/pin` | Current PIN (onboarding) |
| 📋 GET | `/api/files` | Received files list (newest first) |
| 📤 POST | `/api/upload` | Single upload (staged until confirmed) |
| 🧩 POST | `/api/upload/chunk` | Chunk upload (request / session / filename / path / size / index / total + chunk) |
| 🔍 GET | `/api/upload/status?session=` | Chunk progress (resume basis) |
| ✅ POST | `/api/upload/commit` | Stitch when all chunks arrive (requires receiver confirmation) |
| 📝 POST | `/api/upload/request` | Register manifest (name / size / SHA-256 / relative path) |
| 👀 GET | `/api/upload/requests` | Pending confirmations (receiver polls) |
| 🤝 POST | `/api/upload/confirm` | Receiver accepts / rejects |
| 📋 GET | `/api/clipboard` | Read clipboard text (polling) |
| 📨 POST | `/api/clipboard/send` | Send text (≤64KB) |
| ⬇️ GET | `/download/{filename}` | Download (Range supported) |

## 📦 Installation & Distribution

**🧑‍💻 Installer (recommended)** — run `npx tauri build` to produce
`FileShell_1.0.0_x64-setup.exe`: double-click, language selector (中文/English),
WebView2 runtime auto-installed silently, data lands in `%APPDATA%\FileShell`
(survives uninstall).

**🚀 Portable** — copy `server/target/release/file-shell.exe` (CLI) or
`app/src-tauri/target/release/file-shell-app.exe` (windowed). Done.

**⌨️ CLI** — `start.bat` (Windows) / `start.sh` (macOS / Linux);
compiles the backend on first run.

## 🚀 Quick Start

```bash
git clone <repo> && cd file-shell
cd server && cargo build --release     # ~10 min first time

./start.bat                            # Windows; macOS/Linux: bash start.sh
```

The terminal prints your access URLs and PIN. Connect both devices to the
same hotspot, open the URL on the other device, enter the PIN. 🎉

## 🔧 Development

```bash
cd server
cargo build            # debug build
cargo test             # unit tests (filename safety, etc.)
cargo build --release  # release build

cd app/src-tauri
cargo run              # Tauri shell (single process: backend + window)
npx tauri build        # build installer

python tools/selftest.py          # 12-check self-test (any backend)
python tools/selftest.py 49045    # custom port
```

## 📁 Project Structure

```
server/                Rust backend (lib + CLI dual targets)
  src/
    lib.rs             Library entry: file_shell::run() (Tauri/mobile entry)
    main.rs           CLI entry
    api.rs            Pages / endpoints / single upload / download (Range)
    chunked.rs        Chunk endpoints + confirm gate + streaming readers
    confirm.rs        Receiver confirmation + staging + SHA-256 re-verify
    clipboard.rs      Clipboard text transfer
    netinfo.rs        Local IP detection (UDP probe + hostname lookup)
    filenames.rs      Filename safety + structured landing (land_path)
  static/             Frontend: index.html / app.css / app.js / qrcode.js / sha256.js

app/                  Tauri desktop shell
  src-tauri/
    tauri.conf.json   Bundle config (NSIS + WebView2 bootstrapper)

desktop/              Electron shell (backup; Tauri is primary)
tools/
  selftest.py        12-check self-test
  qr_verify.py       QR four-layer cross-validation
```

## 🗺️ Roadmap

- [x] MVP: upload / download / progress / multi-file / drag / address detection
- [x] QR scan direct-connect
- [x] Resumable chunked uploads
- [x] Completion notifications
- [x] Receiver confirmation
- [x] Tauri desktop shell
- [x] PIN gate
- [x] SHA-256 integrity
- [x] Folder transfer
- [x] Clipboard text
- [x] NSIS installer (ready-to-install)
- [ ] HTTPS self-signed cert (optional: unlocks secure-context browser APIs)
- [ ] Capacitor mobile packaging (Android / iOS server scenarios)

## ⚠️ Known Limitations

- Traffic is plaintext HTTP (sniffable on LAN); PIN gates access & operations — HTTPS is an open evaluation item
- Public Wi-Fi AP isolation blocks device-to-device traffic — use a self-hosted hotspot
- iOS Safari large downloads are flaky; prefer iOS as the *sender*
- Real-device cross-device testing is pending (in development)

## 📄 License

MIT
