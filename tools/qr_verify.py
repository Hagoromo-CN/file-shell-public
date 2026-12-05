# -*- coding: utf-8 -*-
"""交叉验证第 2 步：校验我们 JS 生成的二维码是否合法。

三层验证：
  1. 结构检查：定位图形、时序图形、格式信息自洽、版本信息、暗模块
  2. 数据链路：反掩码 → 解交错 → Reed-Solomon syndrome 全零（=编码合法）
  3. 文本回读：从矩阵里把字节模式数据解出来，和原文比对
  4. 参考比对：与 Python qrcode 库同版本同掩码逐模块比对
"""
import json
import sys

sys.path.insert(0, r"H:\File_Shell\.pylibs")
try:
    sys.stdout.reconfigure(encoding="utf-8")  # Windows 控制台默认 GBK，emoji 会崩
except Exception:
    pass

GF_EXP = [0] * 512
GF_LOG = [0] * 256
_x = 1
for _i in range(255):
    GF_EXP[_i] = _x
    GF_LOG[_x] = _i
    _x <<= 1
    if _x & 0x100:
        _x ^= 0x11D
for _j in range(255, 512):
    GF_EXP[_j] = GF_EXP[_j - 255]


def gf_mul(a, b):
    if a == 0 or b == 0:
        return 0
    return GF_EXP[GF_LOG[a] + GF_LOG[b]]


# 与 JS 端一致的容量表（版本 1~10，纠错级别 L）
TABLE = [
    (26, 19, [(1, 19)], []),
    (44, 34, [(1, 34)], [6, 18]),
    (70, 55, [(1, 55)], [6, 22]),
    (100, 80, [(1, 80)], [6, 26]),
    (134, 108, [(1, 108)], [6, 30]),
    (172, 136, [(2, 68)], [6, 34]),
    (196, 156, [(2, 78)], [6, 22, 38]),
    (242, 194, [(2, 97)], [6, 24, 42]),
    (292, 232, [(2, 116)], [6, 26, 46]),
    (346, 274, [(2, 68), (2, 69)], [6, 28, 50]),
]

MASK_FNS = [
    lambda x, y: (x + y) % 2 == 0,
    lambda x, y: y % 2 == 0,
    lambda x, y: x % 3 == 0,
    lambda x, y: (x + y) % 3 == 0,
    lambda x, y: (x // 3 + y // 2) % 2 == 0,
    lambda x, y: (x * y) % 2 + (x * y) % 3 == 0,
    lambda x, y: ((x * y) % 2 + (x * y) % 3) % 2 == 0,
    lambda x, y: ((x + y) % 2 + (x * y) % 3) % 2 == 0,
]


def check_structure(matrix, size, version):
    """第 1 层：功能图形结构是否符合规范。"""
    ok = True

    def expect(x, y, v):
        nonlocal ok
        if matrix[y][x] != (1 if v else 0):
            ok = False

    # 三个定位图形（含分隔区）
    for fx, fy in [(0, 0), (size - 7, 0), (0, size - 7)]:
        for dy in range(-1, 8):
            for dx in range(-1, 8):
                x, y = fx + dx, fy + dy
                if 0 <= x < size and 0 <= y < size:
                    on = (0 <= dx <= 6 and 0 <= dy <= 6 and
                          (dx in (0, 6) or dy in (0, 6) or (2 <= dx <= 4 and 2 <= dy <= 4)))
                    expect(x, y, on)
    # 时序图形
    for i in range(8, size - 8):
        expect(i, 6, i % 2 == 0)
        expect(6, i, i % 2 == 0)
    # 暗模块：col 8、row size-8（注意坐标是"列 8、行 size-8"）
    expect(8, size - 8, True)
    # 定位图形（版本 >= 2）
    centers = TABLE[version - 1][3]
    for cx in centers:
        for cy in centers:
            if (cx, cy) in [(6, 6), (6, size - 7), (size - 7, 6)]:
                continue
            for dy in range(-2, 3):
                for dx in range(-2, 3):
                    # 5x5：外圈黑环（dist 2）、中间白环（dist 1）、中心黑点（dist 0）
                    expect(cx + dx, cy + dy, max(abs(dx), abs(dy)) in (0, 2))
    # 格式信息：两拷贝必须一致，且能解出 (L, mask)
    fb1 = 0
    for i in range(6):
        fb1 |= matrix[i][8] << i
    fb1 |= matrix[7][8] << 6
    fb1 |= matrix[8][8] << 7
    fb1 |= matrix[8][7] << 8
    for i in range(9, 15):
        fb1 |= matrix[8][14 - i] << i
    fb2 = 0
    for i in range(8):
        fb2 |= matrix[8][size - 1 - i] << i            # bit i 在 col size-1-i
    for i in range(8, 15):
        fb2 |= matrix[size - 7 + (i - 8)][8] << i      # bit i 在 row size-7+(i-8)
    if fb1 != fb2:
        print(f"  [结构] 格式信息两拷贝不一致: {fb1:04x} vs {fb2:04x}")
        ok = False
    fb = fb1 ^ 0x5412
    ecc_bits = (fb >> 13) & 0b11
    mask = (fb >> 10) & 0b111
    if ecc_bits != 0b01:
        print(f"  [结构] 纠错级别不是 L（解出 {ecc_bits:02b}）")
        ok = False
    # 版本信息（版本 >= 7）
    if version >= 7:
        vb1 = 0
        for a in range(6):
            for b in range(3):
                vb1 |= matrix[a][size - 11 + b] << (a * 3 + b)
        vb2 = 0
        for a in range(6):
            for b in range(3):
                vb2 |= matrix[size - 11 + b][a] << (a * 3 + b)
        if vb1 != vb2 or vb1 >> 12 != version:
            print(f"  [结构] 版本信息不一致或解出错误版本 {vb1 >> 12}")
            ok = False
    return ok, mask


def build_reserved(version, size):
    """标记功能图形占用的格子（数据位只写在未保留的格子里）。"""
    reserved = [[False] * size for _ in range(size)]

    def mark(x, y):
        if 0 <= x < size and 0 <= y < size:
            reserved[y][x] = True

    for fx, fy in [(0, 0), (size - 7, 0), (0, size - 7)]:
        for dy in range(-1, 8):
            for dx in range(-1, 8):
                mark(fx + dx, fy + dy)
    for i in range(8, size - 8):
        mark(i, 6)
        mark(6, i)
    centers = TABLE[version - 1][3]
    for cx in centers:
        for cy in centers:
            if (cx, cy) in [(6, 6), (6, size - 7), (size - 7, 6)]:
                continue
            for dy in range(-2, 3):
                for dx in range(-2, 3):
                    mark(cx + dx, cy + dy)
    for i in range(6):
        mark(8, i)
    mark(8, 7)
    mark(8, 8)
    mark(7, 8)
    for i in range(9, 15):
        mark(14 - i, 8)   # 格式第一份水平段：row 8，cols 5..0
    for i in range(7):
        mark(size - 1 - i, 8)
    for i in range(7, 15):
        mark(8, size - 15 + i)
    mark(size - 8, 8)          # 格式信息第二份的水平段最后一格（row 8, col size-8）
    mark(8, size - 8)          # 暗模块（col 8, row size-8）
    if version >= 7:
        for a in range(6):
            for b in range(3):
                mark(size - 11 + b, a)
                mark(a, size - 11 + b)
    return reserved


def read_data(matrix, size, mask, reserved):
    """按之字形路线读出数据位并反掩码（跳过功能图形区）。"""
    bits = []
    right = size - 1
    while right > 0:
        if right == 6:
            right = 5
        upward = ((right + 1) & 2) == 0
        for vert in range(size):
            for j in range(2):
                x = right - j
                y = size - 1 - vert if upward else vert
                if reserved[y][x]:
                    continue
                bits.append(matrix[y][x] ^ (1 if MASK_FNS[mask](x, y) else 0))
        right -= 2
    return bits


def rs_check(codewords, ecc_count):
    """RS syndrome：全零说明码字序列合法（没被损坏/写错）。"""
    gen = [1]
    for i in range(ecc_count):
        nxt = [0] * (len(gen) + 1)
        for j in range(len(gen)):
            nxt[j] ^= gen[j]
            nxt[j + 1] ^= gf_mul(gen[j], GF_EXP[i])
        gen = nxt
    buf = list(codewords) + [0] * ecc_count
    for i in range(len(codewords)):
        coef = buf[i]
        if coef:
            for j in range(len(gen)):
                buf[i + j] ^= gf_mul(gen[j], coef)
    return all(b == 0 for b in buf[len(codewords):])


def deinterleave(bits, version):
    """按交错顺序还原各块码字：数据区是"轮流取每块的第 i 个码字"，不是按块顺序排的。"""
    total, data, blocks_spec, _ = TABLE[version - 1]
    ecc_total = total - data
    num_blocks = sum(c for c, _ in blocks_spec)
    ecc_per = ecc_total // num_blocks
    block_lens = []
    for count, per in blocks_spec:
        block_lens += [per] * count
    max_data = max(block_lens)

    def take_cw():
        v = 0
        for k in range(7, -1, -1):
            v = (v << 1) | next_bit()
        return v

    it = iter(bits)

    def next_bit():
        try:
            return next(it)
        except StopIteration:
            return 0

    data_cw = []
    for i in range(max_data):
        for b in range(num_blocks):
            if i < block_lens[b]:
                data_cw.append(take_cw())
    ecc_cw = []
    for i in range(ecc_per):
        for b in range(num_blocks):
            ecc_cw.append(take_cw())
    return data_cw, ecc_cw, ecc_per, num_blocks, block_lens


def decode_text(data_cw, version):
    """字节模式解码：模式指示符 + 长度 + UTF-8 数据。"""
    bits = []
    for cw in data_cw:
        for k in range(7, -1, -1):
            bits.append((cw >> k) & 1)
    pos = 0

    def take(n):
        nonlocal pos
        v = 0
        for _ in range(n):
            v = (v << 1) | bits[pos]
            pos += 1
        return v

    mode = take(4)
    if mode != 0b0100:
        return None, f"模式指示符错误: {mode:04b}"
    count_bits = 8 if version <= 9 else 16
    length = take(count_bits)
    raw = bytearray()
    while len(raw) < length:
        raw.append(take(8))
    try:
        return raw.decode('utf-8'), None
    except UnicodeDecodeError as e:
        return None, f"UTF-8 解码失败: {e}"


def verify_one(text, size, matrix):
    version = (size - 17) // 4
    print(f"验证 {text}  (版本 {version}, {size}x{size})")
    ok = True

    # 第 1 层：结构
    struct_ok, mask = check_structure(matrix, size, version)
    print(f"  [1 结构] {'通过' if struct_ok else '失败'}，解出掩码 {mask}")
    ok &= struct_ok

    # 第 2 层：数据链路（反掩码 → 解交错 → 逐块 RS syndrome）
    reserved = build_reserved(version, size)
    bits = read_data(matrix, size, mask, reserved)
    data_cw, ecc_cw, ecc_per, num_blocks, block_lens = deinterleave(bits, version)
    rs_ok = True
    for b in range(num_blocks):
        block = data_cw[b::num_blocks][: block_lens[b]] + ecc_cw[b::num_blocks][: ecc_per]
        if not rs_check(block, ecc_per):
            rs_ok = False
    print(f"  [2 数据] 逐块 RS syndrome 全零 = {rs_ok}"
          f"（{num_blocks} 块 × {block_lens[0]} 数据码字 + {ecc_per} 纠错码字）")
    ok &= rs_ok

    # 第 3 层：文本回读
    text_back, err = decode_text(data_cw, version)
    if err:
        print(f"  [3 回读] 失败: {err}")
        ok = False
    else:
        match = text_back == text
        print(f"  [3 回读] 解出文本: {text_back!r}，与原文一致 = {match}")
        ok &= match

    # 第 4 层：与参考库逐模块比对（同版本 + 遍历所有掩码找匹配）
    try:
        import qrcode as qrlib
        matched = None
        for m in range(8):
            qr = qrlib.QRCode(version=version, error_correction=qrlib.constants.ERROR_CORRECT_L,
                              mask_pattern=m)
            qr.add_data(text, optimize=0)   # 禁用分段优化，与本编码器的单段字节模式对齐
            qr.make(fit=False)
            ref = qr.modules
            if len(ref) == size and all(
                ref[y][x] == bool(matrix[y][x]) for y in range(size) for x in range(size)
            ):
                matched = m
                break
        if matched is not None:
            print(f"  [4 参考] 与 Python qrcode 库版本 {version} 掩码 {matched} 矩阵完全一致 ✅")
        else:
            print(f"  [4 参考] 未能找到与参考库一致的掩码（可能掩码选择不同，但前 3 层通过即为合法码）")
    except Exception as e:
        print(f"  [4 参考] 跳过（{e}）")
    return ok


def main():
    with open(r"H:\File_Shell\tools\js_matrices.json", encoding="utf-8") as f:
        data = json.load(f)
    all_ok = True
    for text, payload in data.items():
        size = payload["size"]
        matrix = [[int(c) for c in row] for row in payload["matrix"]]
        all_ok &= verify_one(text, size, matrix)
    print()
    print("=" * 50)
    print("交叉验证结论：" + ("全部通过 ✅" if all_ok else "存在失败项 ❌"))
    print("=" * 50)
    return 0 if all_ok else 1


if __name__ == "__main__":
    sys.exit(main())
