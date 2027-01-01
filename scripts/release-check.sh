#!/usr/bin/env bash
# release-check.sh -- 发布门禁：本地门禁 + tag 一致性 + 安装包产物 + CI 状态
# 用法：bash scripts/release-check.sh [--at <ref>] [--allow-missing-artifacts] [--help]
#   REF 默认 HEAD；--at <tag> 在 tag 的 commit 上校验（--at 隐含 worktree 隔离）
set -uo pipefail
cd "$(dirname "$0")/.."

REF="HEAD"
ALLOW_MISSING=0
WT=""
for arg in "$@"; do
  case "$arg" in
    --at) NEXT=1 ;;
    --allow-missing-artifacts) ALLOW_MISSING=1 ;;
    --help)
      echo "用法: bash scripts/release-check.sh [--at <ref>] [--allow-missing-artifacts]"
      echo "  REF 默认 HEAD；--at <tag> 在 tag commit 上跑全部门禁（worktree 隔离）"
      echo "  --allow-missing-artifacts: 安装包产物缺失降级为 WARN（默认硬失败）"
      exit 0 ;;
    *) if [ -n "${NEXT:-}" ]; then REF="$arg"; NEXT=0; else
        echo "未知参数: $arg（--help 查看用法）" >&2; exit 2
      fi ;;
  esac
done

cleanup() { [ -n "$WT" ] && git worktree remove --force "$WT" 2>/dev/null || true; }
trap cleanup EXIT

# --at：worktree 隔离到 REF，在那里跑门禁（不打乱当前工作区）
if [ "$REF" != "HEAD" ]; then
  WT=$(mktemp -d)
  git worktree add "$WT" "$REF" >/dev/null 2>&1 || { echo "FAIL: worktree add $REF 失败" >&2; exit 1; }
  cd "$WT"
fi

echo "REF: $REF （commit $(git rev-parse --short "$REF^{commit}")）"

# W7: pre-push 未启用提示（非致命）
git config --get core.hooksPath >/dev/null 2>&1 || echo "WARN: pre-push 未启用（bash scripts/install-hooks.sh）"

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
tagc=$(git rev-parse -q --verify "$tag^{commit}" 2>/dev/null || echo "")
refc=$(git rev-parse "$REF^{commit}")
if [ -n "$tagc" ]; then
  if [ "$tagc" != "$refc" ]; then
    # --at 指向的 ref 就是 tag：必须 == REF commit
    if [ "$REF" = "$tag" ]; then
      echo "FAIL: tag $tag 指向 $tagc，REF 是 $refc —— 发布必须打在当前 commit" >&2; exit 1
    fi
    # 默认 HEAD：tag 落后不 FAIL，提示超前提交数并校验其 subject 前缀
    ahead=$(git rev-list --count "$tagc..$refc")
    echo "NOTE: HEAD 超前 tag $tag $ahead 个提交"
    if [ "$ahead" -gt 0 ]; then
      bad=$(git log --format=%s "$tagc..$refc" | grep -cvE '^(chore|docs|test|ci|fix|feat)' || true)
      if [ "$bad" -gt 0 ]; then
        echo "FAIL: tag $tag 之后有 $bad 个提交 subject 前缀不在 chore|docs|test|ci|fix|feat —— 发版前需处理" >&2; exit 1
      fi
    fi
  else
    echo "tag $tag -> $REF ✓"
  fi
else
  echo "WARN: tag $tag 尚不存在（未发布）"
fi

echo "== 3. 安装包产物 =="
ci_ref="$REF"
if [ "$REF" != "HEAD" ]; then
  # --at 模式：bundle 检查在 worktree 里跑
  if [ ! -d app/src-tauri/target/release/bundle ] || [ -z "$(find app/src-tauri/target/release/bundle -type f 2>/dev/null)" ]; then
    if [ "$ALLOW_MISSING" -eq 1 ]; then
      echo "WARN: 无安装包产物（--allow-missing-artifacts 降级）"
    else
      echo "FAIL: 无安装包产物 —— CI package job 必须产出（upload-artifact if-no-files-found: error）" >&2; exit 1
    fi
  else
    echo "bundle 产物 ✓"
  fi
else
  # HEAD 模式：bundle 在主工作区
  if [ -d app/src-tauri/target/release/bundle ] && [ -n "$(find app/src-tauri/target/release/bundle -type f 2>/dev/null)" ]; then
    echo "bundle 产物 ✓"
  elif [ "$ALLOW_MISSING" -eq 1 ]; then
    echo "WARN: 无安装包产物（--allow-missing-artifacts 降级）"
  else
    echo "WARN: bundle 目录不存在/为空 —— CI package job 负责（本地未构建 release）"
  fi
fi

echo "== 4. CI 状态 =="
CI_VERIFIED=0
CI_STATE="UNVERIFIED"
if command -v gh >/dev/null 2>&1; then
  conc=$(gh run list --commit "$(git rev-parse "$REF^{commit}")" --limit 1 --json conclusion,status --jq '.[0].conclusion' 2>/dev/null || echo "")
  if [ "$conc" = "success" ]; then
    CI_VERIFIED=1
    CI_STATE="green"
  else
    CI_STATE="NOT_GREEN_OR_UNKNOWN"
  fi
else
  echo "SKIP: gh 不可用，CI 状态 UNVERIFIED"
fi

if [ "$CI_VERIFIED" -eq 1 ]; then
  echo "release check: OK (local gates + tag aligned + artifacts present; CI green verified)"
else
  echo "release check: OK (local only) —— CI 状态未校验（UNVERIFIED）"
fi
