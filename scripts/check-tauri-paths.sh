#!/usr/bin/env bash
# check-tauri-paths.sh -- U5: 桌面壳不得用编译期路径存运行数据
set -u
fail=0
cd "$(dirname "$0")/.." || exit 2
f=app/src-tauri/src/lib.rs

if grep -q 'env!("CARGO_MANIFEST_DIR")' "$f"; then
  echo "FAIL: $f 仍使用 env!(\"CARGO_MANIFEST_DIR\")（release 指向编译机路径）"; fail=1
fi
# run_desktop 必须从 AppHandle 取 app_data_dir()（run_android 里的不算数）
if ! awk '/fn run_desktop/,/^}/' "$f" | grep -q 'app\.path().app_data_dir()'; then
  echo "FAIL: run_desktop 未从 AppHandle 取 app_data_dir()"; fail=1
fi
# APPDATA 只允许出现在 desktop_data_dir 里
n=$(grep -c 'APPDATA' "$f" || true)
if [ "$n" -gt 1 ]; then
  echo "FAIL: APPDATA 出现 $n 次，只允许在 desktop_data_dir 中出现 1 次"; fail=1
fi
[ "$fail" -eq 0 ] && echo "tauri path guard: OK" || exit 1
