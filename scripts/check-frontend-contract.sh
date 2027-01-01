#!/usr/bin/env bash
# check-frontend-contract.sh -- 前端与后端门禁契约的结构守卫
# U4: /api/logs 必须带 PIN；U8: 确认失败必须可见、landed 必须用 ??
set -u
fail=0
cd "$(dirname "$0")/.." || exit 2

if ! grep -q "fsFetch('/api/logs')" app/web/src/lib/api.ts; then
  echo "FAIL: fetchLogs 未使用 fsFetch（/api/logs 会 403）"; fail=1
fi
if grep -q 'fetch(`${base()}/api/logs`)' app/web/src/lib/api.ts; then
  echo "FAIL: fetchLogs 仍在用裸 fetch"; fail=1
fi
if ! grep -q 'data.ok !== true' app/web/src/App.tsx; then
  echo "FAIL: answerPending 未处理失败分支（静默失败）"; fail=1
fi
if ! grep -q 'landed?.length ??' app/web/src/App.tsx; then
  echo "FAIL: landedCount 必须用 ??（|| 会把 0 个落地说成 N 个）"; fail=1
fi

[ "$fail" -eq 0 ] && echo "frontend contract guard: OK" || exit 1
