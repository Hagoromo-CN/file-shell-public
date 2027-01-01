#!/usr/bin/env bash
# pre-push-check.sh -- push 前本地门禁：语法 + 前端契约 + 隔离守卫
# （CI 之外的本地第一道防线；故意语法错/坏轮询必须 EXIT≠0）
set -euo pipefail
cd "$(dirname "$0")/.."

bash scripts/check-syntax.sh
bash scripts/check-frontend-contract.sh
bash scripts/check-test-isolation.sh
echo "pre-push check: OK"
