@echo off
chcp 65001 >nul
title File Shell - 局域网文件互传
cd /d "%~dp0"

echo.
echo ============================================
echo   File Shell  正在启动...
echo ============================================
echo.

rem 后端是 Rust 写的（H:\File_Shell\server），产物是单个可执行文件，
rem 不需要 Python、不需要装任何依赖 —— 用户机器上"即开即用"。

set "EXE=%~dp0server\target\release\file-shell.exe"

if not exist "%EXE%" (
    rem 没有现成二进制：尝试用 cargo 编译（开发机上有 Rust 工具链时）
    where cargo >nul 2>nul
    if errorlevel 1 (
        echo [错误] 没找到现成的 file-shell.exe，也没有 cargo。
        echo        请到 https://rustup.rs 安装 Rust 工具链后重试，
        echo        或向开发者索取已编译好的 server\target\release\file-shell.exe。
        echo.
        pause
        exit /b 1
    )
    echo [提示] 首次运行，正在编译后端（只需一次，约几分钟）...
    pushd "%~dp0server"
    cargo build --release
    if errorlevel 1 (
        echo.
        echo [错误] 编译失败，请把上面的错误信息反馈给开发者。
        popd
        pause
        exit /b 1
    )
    popd
    echo.
)

"%EXE%"

echo.
echo 服务已停止。
pause
