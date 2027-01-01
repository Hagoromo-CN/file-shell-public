#!/usr/bin/env bash
# check-banner-order.sh -- U9: 横幅必须在 ext 端口绑定之后打印
set -u
cd "$(dirname "$0")/.." || exit 2
f=server/src/lib.rs
# 调用行：所有 print_banner( 中排除函数定义行（兼容"加参数前/后"两种签名）
b=$(grep -n 'print_banner(' "$f" | grep -v 'pub fn print_banner' | head -1 | cut -d: -f1)
e=$(grep -n 'bind(ext_addr)' "$f" | head -1 | cut -d: -f1)
if [ -z "${b:-}" ] || [ -z "${e:-}" ]; then
  echo "SKIP: 未能定位 print_banner 调用 / bind(ext_addr)，请人工核对（b=$b e=$e）"; exit 2
fi
if [ "$b" -lt "$e" ]; then
  echo "FAIL: print_banner 在第 $b 行，早于 ext bind 第 $e 行（会展示不可用 URL）"; exit 1
fi
echo "banner order guard: OK ($b > $e)"
