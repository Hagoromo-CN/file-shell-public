#!/usr/bin/env bash
# check-syntax.sh -- 所有交付脚本必须先过语法，再谈功能（上一轮 e2e.sh 语法错由此漏网）
set -euo pipefail
cd "$(dirname "$0")/.."
for f in scripts/*.sh tools/*.sh tools/e2e-browser/*.js; do
  [ -e "$f" ] || continue
  case "$f" in
    *.sh) bash -n "$f" ;;
    *.js) node --check "$f" ;;
  esac
done
echo "syntax guard: OK"
