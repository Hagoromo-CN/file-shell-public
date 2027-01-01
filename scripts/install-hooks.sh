#!/usr/bin/env bash
# W7: 幂等启用仓库内 hooks（只写本仓库 --local，不动全局配置）
set -euo pipefail
cd "$(dirname "$0")/.."
git config --local core.hooksPath .githooks
echo "pre-push 门禁已启用：$(git config --get core.hooksPath)"
