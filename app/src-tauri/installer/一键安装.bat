@echo off
title File Shell Installer v1.0.0

echo.
echo  ==================================================
echo    File Shell Installer v1.0.0
echo    Self-contained compile installer
echo    No admin required, no pre-requisites
echo  ==================================================
echo.
echo  This installer will:
echo    1. Install Rust toolchain (~2 min, 150MB download)
echo    2. Compile File Shell (~5-10 min)
echo    3. Install and create shortcuts
echo.
echo  Total time: 10-15 min. Keep network open.
echo  Press Ctrl+C to cancel.
echo.

set "RUSTUP=%~dp0rustup-init.exe"
set "RUST_HOME=%LOCALAPPDATA%\FileShell\Rust"
set "BUILD_DIR=%LOCALAPPDATA%\FileShell\build"
set "INSTALL_DIR=%LOCALAPPDATA%\File Shell"
set "DATA_DIR=%APPDATA%\FileShell"

REM 1. Install Rust toolchain
echo  [1/3] Installing Rust toolchain...
set "RUSTUP_HOME=%RUST_HOME%"
set "CARGO_HOME=%RUST_HOME%"
set "PATH=%RUST_HOME%\bin;%PATH%"
"%RUSTUP%" -y --default-toolchain stable --profile minimal --no-modify-path
if errorlevel 1 (
  echo.
  echo  [ERROR] Rust install failed. Check network and retry.
  pause
  exit /b 1
)
echo  [OK] Rust installed.

REM 2. Extract source and compile
echo  [2/3] Compiling File Shell...
set "SRC_DIR=%~dp0src"
if not exist "%BUILD_DIR%" mkdir "%BUILD_DIR%"

robocopy "%SRC_DIR%\server" "%BUILD_DIR%\server" /E /XD target /NFL /NDL /NJH /NJS /NC /NS >nul
robocopy "%SRC_DIR%\app" "%BUILD_DIR%\app" /E /XD target /NFL /NDL /NJH /NJS /NC /NS >nul

cd /d "%BUILD_DIR%\server"
cargo build --release
if errorlevel 1 (
  echo.
  echo  [ERROR] Compile failed. Send the error above to the developer.
  pause
  exit /b 1
)
echo  [OK] Compilation complete.

REM 3. Install
echo  [3/3] Installing File Shell...
if not exist "%INSTALL_DIR%" mkdir "%INSTALL_DIR%"
copy /y "%BUILD_DIR%\app\target\release\file-shell-app.exe" "%INSTALL_DIR%\file-shell-app.exe" >nul

REM Create shortcuts
powershell -Command "$ws = New-Object -ComObject WScript.Shell; $s = $ws.CreateShortcut([Environment]::GetFolderPath('Desktop') + '\File Shell.lnk'); $s.TargetPath = '%INSTALL_DIR%\file-shell-app.exe'; $s.Save()"
if not exist "%APPDATA%\Microsoft\Windows\Start Menu\Programs\File Shell" mkdir "%APPDATA%\Microsoft\Windows\Start Menu\Programs\File Shell"
powershell -Command "$ws = New-Object -ComObject WScript.Shell; $s = $ws.CreateShortcut([Environment]::GetFolderPath('Programs') + '\File Shell\File Shell.lnk'); $s.TargetPath = '%INSTALL_DIR%\file-shell-app.exe'; $s.Save()" 2>nul

echo.
echo  ==================================================
echo    Installation complete!
echo    Desktop shortcut created - double-click to start.
echo    Data directory: %DATA_DIR%\downloads
echo  ==================================================
echo.
echo  Press any key to exit...
pause >nul
