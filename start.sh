#!/usr/bin/env bash
# File Shell 启动脚本（macOS / Linux）
# 用法：bash start.sh
#
# 后端是 Rust 写的（server/ 目录），产物是单个可执行文件，
# 不需要 Python、不需要装任何依赖。

set -e
cd "$(dirname "$0")"

echo
echo "============================================"
echo "  File Shell  正在启动..."
echo "============================================"
echo

EXE="server/target/release/file-shell"

if [ ! -f "$EXE" ]; then
  # 没有现成二进制：尝试用 cargo 编译（开发机上有 Rust 工具链时）
  if ! command -v cargo >/dev/null 2>&1; then
    echo "[错误] 没找到现成的 $EXE，也没有 cargo。"
    echo "       请到 https://rustup.rs 安装 Rust 工具链后重试，"
    echo "       或向开发者索取已编译好的 $EXE。"
    exit 1
  fi
  echo "[提示] 首次运行，正在编译后端（只需一次，约几分钟）..."
  (cd server && cargo build --release)
  echo
fi

exec "$EXE"
