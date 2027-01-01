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

# T08: external 页面路径不得出现在"前端会请求"的清单里
if grep -q "fetchDownloadToken" app/web/src/lib/api.ts && grep -q "!extPage" app/web/src/App.tsx; then
  echo "OK: external UI gated"
else
  echo "FAIL: external page still exposes download/list UI" >&2; exit 1
fi
# T08: /api/auth/check 必须同时存在于两个 router
[ "$(grep -c '"/api/auth/check"' server/src/lib.rs)" -ge 2 ] || { echo "FAIL: /api/auth/check missing in a router" >&2; exit 1; }

# T01: 轮询不得在 Promise.all 里并发 fetchFiles（external 404 会打断整轮）
if sed -n '/const info, filesData\|const \[info, filesData/,/fetchClipboard()/p' app/web/src/App.tsx | grep -q "fetchFiles()"; then
  echo "FAIL: 轮询仍在并发 fetchFiles（external 404 会打断整轮）" >&2; exit 1
fi

[ "$fail" -eq 0 ] && echo "frontend contract guard: OK" || exit 1
