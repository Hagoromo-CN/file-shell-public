#!/usr/bin/env bash
# check-tag-version.sh -- tag 名必须等于该 commit 的 server/Cargo.toml version。
# 2f28711 上 45 个历史 tag 全部偏移一版（tag 打在版本 bump 之前，抽检 4 个：
# v0.21.0->0.20.1 / v0.20.1->0.20.0 / v0.20.0->0.19.0 / v0.19.0->0.18.0）。历史无法
# 在不改写历史（禁止 force）前提下修正，故本守卫只作用于"本脚本引入之后"
# 创建的 tag（基线 = 引入本脚本的 commit）；历史漂移记入 CHANGELOG。
set -u
fail=0
# 基线：引入本脚本的 commit；只检查它之后创建的 tag（未来发布受约束）
BASE=$(git rev-list -1 HEAD -- scripts/check-tag-version.sh 2>/dev/null || echo none)
for t in $(git tag -l 'v*'); do
  c=$(git rev-parse -q --verify "$t^{commit}" 2>/dev/null || continue)
  # 只查基线之后的 tag（历史 tag 豁免——它们的漂移已记录在案）
  if [ -n "$BASE" ] && [ "$BASE" != "none" ] && ! git merge-base --is-ancestor "$BASE" "$c" 2>/dev/null; then
    continue
  fi
  v=$(git show "$t:server/Cargo.toml" 2>/dev/null | grep -m1 '^version' | cut -d'"' -f2)
  if [ -z "$v" ]; then echo "FAIL: $t 读不到 server/Cargo.toml 版本（浅克隆？需 fetch-depth: 0）" >&2; fail=1; continue; fi
  if [ "v$v" != "$t" ]; then echo "FAIL: $t 指向的版本是 $v（tag 早于版本 bump）" >&2; fail=1; fi
done
if [ "$fail" -eq 0 ]; then echo "tag/version guard: OK"; fi
exit "$fail"
