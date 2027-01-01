#!/usr/bin/env bash
# self-test-guards.sh -- 证明 check-frontend-contract.sh 能抓到"轮询并发 fetchFiles"回归
set -uo pipefail
cd "$(dirname "$0")/.."
# 变异：把轮询还原成 865e383a 的 Promise.all 并发形态（守卫检测的正是这个形态）
node scripts/_mutate_poll.js app/web/src/App.tsx >/dev/null
if bash scripts/check-frontend-contract.sh >/dev/null 2>&1; then
  git checkout -- app/web/src/App.tsx
  echo "FAIL: 守卫对坏轮询仍放行（假守卫）" >&2; exit 1
fi
git checkout -- app/web/src/App.tsx
echo "guard catches broken poll: OK"
git diff --quiet app/web/src/App.tsx || { echo "FAIL: 未还原" >&2; exit 1; }
