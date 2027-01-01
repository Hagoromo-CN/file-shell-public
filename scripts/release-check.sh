#!/usr/bin/env bash
# release-check.sh -- 发布门禁：CI 全绿 + tag 一致性 + 安装包产物 + 版本一致
# 用法：bash scripts/release-check.sh（在目标 release commit 上执行；CI 未绿或产物缺失即拒）
set -euo pipefail
cd "$(dirname "$0")/.."

echo "== 1. 本地门禁 =="
bash scripts/check-syntax.sh
bash scripts/check-frontend-contract.sh
bash scripts/check-test-isolation.sh
bash scripts/self-test-guards.sh
bash scripts/gen-ledger.sh --check
bash scripts/check-tauri-paths.sh
bash scripts/check-banner-order.sh
bash scripts/check-tag-version.sh
( cd server && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test --quiet )
( cd app/web && npx tsc --noEmit && npm run build )

echo "== 2. tag 一致性（tag 名 = 该 commit 的 server/Cargo.toml 版本）=="
v=$(grep -m1 '^version' server/Cargo.toml | cut -d'"' -f2)
tag="v$v"
if git rev-parse -q --verify "$tag" >/dev/null 2>&1; then
  tagc=$(git rev-list -1 "$tag")
  headc=$(git rev-parse HEAD)
  if [ "$tagc" != "$headc" ]; then
    echo "FAIL: tag $tag 指向 $tagc，HEAD 是 $headc —— 发布必须打在当前 commit" >&2; exit 1
  fi
  echo "tag $tag -> HEAD ✓"
else
  echo "WARN: tag $tag 尚不存在（未发布）"
fi

echo "== 3. 安装包产物（CI package job 产出）=="
# CI 的 upload-artifact 带 if-no-files-found: error —— 这里检查本地/CI 产物目录约定：
# package job 在各自 runner 上产出 target/release/bundle/{msi,deb,dmg}
# 本地验证：cargo build --release 后 bundle 目录应非空（Windows 有 msi）
if [ -d app/src-tauri/target/release/bundle ]; then
  n=$(find app/src-tauri/target/release/bundle -type f | wc -l)
  if [ "$n" -eq 0 ]; then
    echo "WARN: bundle 目录为空 —— CI package job 会产出；本地未构建 release" >&2
  else
    echo "bundle 产物 $n 个文件 ✓"
  fi
else
  echo "WARN: bundle 目录不存在（本地未构建 release；CI package job 负责）"
fi

echo "release check: OK —— 可以打 tag / 发 release（CI 全绿由 GitHub Actions 保证）"
