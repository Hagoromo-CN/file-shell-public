#!/bin/bash
# check-test-isolation.sh -- T1.6: catch "helper swallowed the serial guard" regression.
# Runtime cannot detect a dropped guard (dropping is legal), so this is a structural check.
set -euo pipefail
cd "$(dirname "$0")/.."

fail=0

# 1) no helper may wrap env_setup (a helper returns and the guard dies with it)
if grep -rn "fn setup()" server/tests/ ; then
  echo "FAIL: helper fn setup() found -- it swallows the serial guard; call common::env_setup() inline" >&2
  fail=1
fi

# 2) no guard may be dropped by binding to a bare underscore
if grep -rnE "let _ = (common::)?env_setup\(" server/tests/ ; then
  echo "FAIL: 'let _ = env_setup()' drops the serial guard instantly" >&2
  fail=1
fi

# 3) every test file that touches process-wide state must hold a named guard
#    at least as many times as it has tests. Pure unit tests (no env_setup /
#    no router / no process globals) are exempt -- they need no serial guard.
for f in server/tests/*.rs ; do
  t=$(grep -cE "^#\[tokio::test|^#\[test\]" "$f" || true)
  g=$(grep -c "let (_g," "$f" || true)
  # T07.1: 文件触碰进程级状态（env_setup 或直接 build_router/external_router/
  # set_var）就必须每测试一守卫；纯函数单测（如 names.rs）豁免。
  uses_env=$(grep -cE "env_setup|build_router|build_external_router|set_var" "$f" || true)
  if [ "$t" -gt 0 ] && [ "$uses_env" -gt 0 ] && [ "$g" -lt "$t" ]; then
    echo "FAIL: $f has $t tests but only $g named guards (let (_g," >&2
    fail=1
  fi
done

if [ "$fail" -ne 0 ]; then
  echo "test isolation guard: FAILED" >&2
  exit 1
fi
echo "test isolation guard: OK"
