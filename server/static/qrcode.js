/*
 * qrcode.js — 纯 JavaScript 二维码生成器（零依赖）
 *
 * 为什么要自己写一个，而不是引 CDN 的库？
 *   热点传文件的场景经常【完全没有外网】。引 CDN 的二维码库，
 *   页面会先去外网拉脚本，拉不到就一片空白。全部本地生成才可靠。
 *
 * 覆盖范围：字节模式（byte mode）+ 纠错级别 L + 版本 1~10。
 *   版本 10-L 可编码 274 字节，足够放下任何 "http://IP:端口" 地址。
 *   字节模式意味着它按 UTF-8 字节编码数据，中文文件名之外的
 *   纯英文 URL 场景完全够用且最常见。
 *
 * 用法：
 *   var matrix = QRCode.encodeText("http://192.168.1.5:8765");
 *   // matrix[y][x] === 1 表示黑模块，0 表示白模块
 */

'use strict';

var QRCode = (function () {

  // ---------------------------------------------------------------- 伽罗瓦域 GF(256)
  // 二维码的纠错（Reed-Solomon）运算在 GF(256) 上做，也就是"256 个元素的有限域"。
  // 乘法不能直接乘，要按本原多项式 0x11D 做循环移位。预先算好指数/对数表，
  // 乘法就从"移位循环"退化成"查表相加"，快且简单。

  var EXP = new Uint8Array(512);
  var LOG = new Uint8Array(256);
  (function () {
    var x = 1;
    for (var i = 0; i < 255; i++) {
      EXP[i] = x;
      LOG[x] = i;
      x <<= 1;
      if (x & 0x100) x ^= 0x11D;   // 本原多项式
    }
    for (var j = 255; j < 512; j++) EXP[j] = EXP[j - 255]; // 方便超界相加
  })();

  function gfMul(a, b) {
    if (a === 0 || b === 0) return 0;
    return EXP[LOG[a] + LOG[b]];
  }

  // ---------------------------------------------------------------- Reed-Solomon 纠错
  // 生成多项式：degree 次的 (x - α^0)(x - α^1)...(x - α^(degree-1))
  function rsGenPoly(degree) {
    var poly = [1];
    for (var i = 0; i < degree; i++) {
      var next = new Array(poly.length + 1).fill(0);
      for (var j = 0; j < poly.length; j++) {
        next[j] ^= poly[j];                       // 乘 x
        next[j + 1] ^= gfMul(poly[j], EXP[i]);    // 乘 α^i
      }
      poly = next;
    }
    return poly;
  }

  // 对 data 做 RS 编码，返回 length = eccCount 的纠错码字
  function rsEncode(data, eccCount) {
    var gen = rsGenPoly(eccCount);
    var buf = data.concat(new Array(eccCount).fill(0));
    for (var i = 0; i < data.length; i++) {
      var coef = buf[i];
      if (coef !== 0) {
        for (var j = 0; j < gen.length; j++) {
          buf[i + j] ^= gfMul(gen[j], coef);
        }
      }
    }
    return buf.slice(data.length);
  }

  // ---------------------------------------------------------------- 容量与分块表（版本 1~10，纠错级别 L）
  // total     : 该版本总码字（数据 + 纠错）
  // data      : 可用于数据（含填充）的码字
  // blocks    : RS 分块布局，[[块数, 每块数据码字], ...]
  // align     : 定位图形中心坐标表
  var TABLE = [
    { total: 26,  data: 19,  blocks: [[1, 19]],                 align: [] },
    { total: 44,  data: 34,  blocks: [[1, 34]],                 align: [6, 18] },
    { total: 70,  data: 55,  blocks: [[1, 55]],                 align: [6, 22] },
    { total: 100, data: 80,  blocks: [[1, 80]],                 align: [6, 26] },
    { total: 134, data: 108, blocks: [[1, 108]],               align: [6, 30] },
    { total: 172, data: 136, blocks: [[2, 68]],                 align: [6, 34] },
    { total: 196, data: 156, blocks: [[2, 78]],                 align: [6, 22, 38] },
    { total: 242, data: 194, blocks: [[2, 97]],                 align: [6, 24, 42] },
    { total: 292, data: 232, blocks: [[2, 116]],               align: [6, 26, 46] },
    { total: 346, data: 274, blocks: [[2, 68], [2, 69]],       align: [6, 28, 50] },
  ];

  function chooseVersion(byteLen) {
    for (var v = 0; v < TABLE.length; v++) {
      if (TABLE[v].data >= byteLen) return v + 1; // 版本从 1 开始
    }
    return -1; // 超过版本 10 容量，调用方应改用短链或升级库
  }

  // ---------------------------------------------------------------- 数据编码（字节模式）
  function encodeData(bytes, version) {
    var v = version - 1;
    var countBits = version <= 9 ? 8 : 16;      // 字符计数指示符位数
    var bits = [];

    function push(val, n) { for (var i = n - 1; i >= 0; i--) bits.push((val >> i) & 1); }

    push(0x4, 4);                                // 模式指示符：0100 = 字节模式
    push(bytes.length, countBits);                // 数据长度
    for (var i = 0; i < bytes.length; i++) push(bytes[i], 8);

    // 结束符：最多补 4 个 0，凑不满就补到数据容量为止
    var capacity = TABLE[v].data * 8;
    for (var t = 0; t < 4 && bits.length < capacity; t++) bits.push(0);

    // 补零到字节边界
    while (bits.length % 8 !== 0) bits.push(0);

    // 填充字节交替 0xEC 0x11（二维码规范规定的填充图案）
    var pad = [0xEC, 0x11];
    var p = 0;
    while (bits.length < capacity) {
      push(pad[p % 2], 8);
      p++;
    }

    // 每 8 位打包成一个码字
    var codewords = [];
    for (var c = 0; c < bits.length; c += 8) {
      var b = 0;
      for (var k = 0; k < 8; k++) b = (b << 1) | bits[c + k];
      codewords.push(b);
    }
    return codewords;
  }

  // 分块 + 纠错 + 交错：数据码字按块切开，各自做 RS，再轮流取一个码字交错
  // （交错是为了让物理上相邻的码字分散到图像不同区域，刮伤一块不至于毁一整个块）
  function interleave(codewords, version) {
    var v = version - 1;
    var spec = TABLE[v].blocks;
    var blocks = [];
    var offset = 0;
    for (var b = 0; b < spec.length; b++) {
      var count = spec[b][0], per = spec[b][1];
      for (var i = 0; i < count; i++) {
        blocks.push(codewords.slice(offset, offset + per));
        offset += per;
      }
    }
    var eccBlocks = blocks.map(function (blk) { return rsEncode(blk, eccPer(version, blk.length)); });
    var maxData = Math.max.apply(null, blocks.map(function (x) { return x.length; }));
    var maxEcc = Math.max.apply(null, eccBlocks.map(function (x) { return x.length; }));
    var out = [];
    for (var i = 0; i < maxData; i++) {
      for (var bi = 0; bi < blocks.length; bi++) {
        if (i < blocks[bi].length) out.push(blocks[bi][i]);
      }
    }
    for (var i2 = 0; i2 < maxEcc; i2++) {
      for (var bi2 = 0; bi2 < eccBlocks.length; bi2++) {
        if (i2 < eccBlocks[bi2].length) out.push(eccBlocks[bi2][i2]);
      }
    }
    return out;
  }

  // 纠错码字数 = (总码字 - 数据码字) / 块数（本表里各块等长）
  function eccPer(version, dataLen) {
    var v = version - 1;
    return (TABLE[v].total - TABLE[v].data) / TABLE[v].blocks.reduce(function (s, b) { return s + b[0]; }, 0);
  }

  // ---------------------------------------------------------------- 模块矩阵
  function buildMatrix(version, finalBits) {
    var size = 17 + 4 * version;
    var m = [];
    for (var y = 0; y < size; y++) m.push(new Array(size).fill(null)); // null = 尚未决定

    function set(x, y, v) { m[y][x] = v; }
    function isReserved(x, y) { return m[y][x] !== null; }

    // --- 定位图形（三个大方块）：让扫码枪快速找到二维码的方向和位置
    function finder(fx, fy) {
      for (var dy = -1; dy <= 7; dy++) {
        for (var dx = -1; dx <= 7; dx++) {
          var x = fx + dx, y = fy + dy;
          if (x < 0 || y < 0 || x >= size || y >= size) continue;
          var on = (dx >= 0 && dx <= 6 && dy >= 0 && dy <= 6) &&
                   (dx === 0 || dx === 6 || dy === 0 || dy === 6 || (dx >= 2 && dx <= 4 && dy >= 2 && dy <= 4));
          set(x, y, on ? 1 : 0); // 外围 1 圈是分隔区（白）
        }
      }
    }
    finder(0, 0);
    finder(size - 7, 0);
    finder(0, size - 7);

    // --- 时序图形：第 6 行/列黑白交替，帮助扫码枪对齐模块网格
    for (var i = 8; i < size - 8; i++) {
      set(i, 6, (i % 2 === 0) ? 1 : 0);
      set(6, i, (i % 2 === 0) ? 1 : 0);
    }

    // --- 定位图形（小的，5x5）
    var centers = TABLE[version - 1].align;
    for (var ci = 0; ci < centers.length; ci++) {
      for (var cj = 0; cj < centers.length; cj++) {
        var cx = centers[ci], cy = centers[cj];
        // 与三个大定位图形重叠的中心不画（规范规定）
        if ((cx === 6 && cy === 6) || (cx === 6 && cy === size - 7) || (cx === size - 7 && cy === 6)) continue;
        for (var dy2 = -2; dy2 <= 2; dy2++) {
          for (var dx2 = -2; dx2 <= 2; dx2++) {
            // 5x5 定位图形：外圈黑环（切比雪夫距离 2）、中间白环（距离 1）、中心黑点
            var dist = Math.max(Math.abs(dx2), Math.abs(dy2));
            set(cx + dx2, cy + dy2, (dist === 2 || dist === 0) ? 1 : 0);
          }
        }
      }
    }

    // --- 格式信息区：先占位（值最后填），防止数据写进来
    var formatCells = [];
    for (var i2 = 0; i2 < 6; i2++) formatCells.push([8, i2]);
    formatCells.push([8, 7], [8, 8], [7, 8]);
    for (var i3 = 9; i3 < 15; i3++) formatCells.push([14 - i3, 8]);
    for (var i4 = 0; i4 < 8; i4++) formatCells.push([size - 1 - i4, 8]);
    for (var i5 = 8; i5 < 15; i5++) formatCells.push([8, size - 15 + i5]);
    formatCells.forEach(function (c) { set(c[0], c[1], 0); });
    // 版本信息区（版本 >= 7 才有）
    if (version >= 7) {
      for (var a = 0; a < 6; a++) {
        for (var b2 = 0; b2 < 3; b2++) {
          set(size - 11 + b2, a, 0);
          set(a, size - 11 + b2, 0);
        }
      }
    }
    // 固定黑模块（规范强制）：第 8 列、第 size-8 行（注意是"列 8、行 size-8"，
    // 坐标顺序写反是这里最经典的 bug，会写到 (size-8, 8) 去）
    set(8, size - 8, 1);

    return { matrix: m, size: size, formatCells: formatCells };
  }

  // ---------------------------------------------------------------- 掩码
  // 数据区要按掩码图案异或，目的是让黑白分布更均衡（避免大片同色干扰扫码）。
  // 8 个候选图案全部试一遍，挑惩罚分最低的。
  var MASK_FNS = [
    function (x, y) { return (x + y) % 2 === 0; },
    function (x, y) { return y % 2 === 0; },
    function (x, y) { return x % 3 === 0; },
    function (x, y) { return (x + y) % 3 === 0; },
    function (x, y) { return (Math.floor(x / 3) + Math.floor(y / 2)) % 2 === 0; },
    function (x, y) { return ((x * y) % 2 + (x * y) % 3) === 0; },
    function (x, y) { return (((x * y) % 2 + (x * y) % 3) % 2) === 0; },
    function (x, y) { return (((x + y) % 2 + (x * y) % 3) % 2) === 0; },
  ];

  // 把数据位按"从右下角向上、之字形"的路线写进矩阵（跳过功能图形区）
  function placeData(matrix, size, bits, maskIdx) {
    var mask = MASK_FNS[maskIdx];
    var i = 0;
    for (var right = size - 1; right > 0; right -= 2) {          // 每次处理两列
      if (right === 6) right = 5;                                   // 跳过时序列
      for (var vert = 0; vert < size; vert++) {                    // 从下往上
        for (var j = 0; j < 2; j++) {
          var x = right - j;
          var upward = ((right + 1) & 2) === 0;                    // 判断当前这趟是上行还是下行
          var y = upward ? size - 1 - vert : vert;
          if (matrix[y][x] !== null) continue;                     // 功能区已占位，跳过
          var bit = i < bits.length ? bits[i] : 0;
          i++;
          matrix[y][x] = bit ^ (mask(x, y) ? 1 : 0);
        }
      }
    }
  }

  // ---------------------------------------------------------------- 惩罚分（选掩码用）
  function penalty(matrix, size) {
    var score = 0;
    // N1：同一行/列连续 5 个以上同色，每个这样的连续段记 3 + (长度-5)
    for (var y = 0; y < size; y++) {
      var run = 1;
      for (var x = 1; x < size; x++) {
        if (matrix[y][x] === matrix[y][x - 1]) run++;
        else { if (run >= 5) score += 3 + run - 5; run = 1; }
      }
      if (run >= 5) score += 3 + run - 5;
    }
    for (var x2 = 0; x2 < size; x2++) {
      var run2 = 1;
      for (var y2 = 1; y2 < size; y2++) {
        if (matrix[y2][x2] === matrix[y2 - 1][x2]) run2++;
        else { if (run2 >= 5) score += 3 + run2 - 5; run2 = 1; }
      }
      if (run2 >= 5) score += 3 + run2 - 5;
    }
    // N2：2x2 同色块，每个记 3 分
    for (var y3 = 0; y3 < size - 1; y3++) {
      for (var x3 = 0; x3 < size - 1; x3++) {
        if (matrix[y3][x3] === matrix[y3][x3 + 1] &&
            matrix[y3][x3] === matrix[y3 + 1][x3] &&
            matrix[y3][x3] === matrix[y3 + 1][x3 + 1]) score += 3;
      }
    }
    // N3：行/列里出现"类定位图形"模式 1011101 两侧带 4 个浅色，每个记 40 分
    var pat1 = '10111010000', pat2 = '00001011101';
    function scanLine(line) {
      var s = '';
      for (var i = 0; i < line.length; i++) s += line[i];
      var cnt = 0;
      for (var k = 0; k + pat1.length <= s.length; k++) {
        if (s.substr(k, pat1.length) === pat1 || s.substr(k, pat1.length) === pat2) cnt++;
      }
      return cnt * 40;
    }
    for (var y4 = 0; y4 < size; y4++) {
      var row = '';
      for (var x4 = 0; x4 < size; x4++) row += matrix[y4][x4];
      score += scanLine(row);
    }
    for (var x5 = 0; x5 < size; x5++) {
      var col = '';
      for (var y5 = 0; y5 < size; y5++) col += matrix[y5][x5];
      score += scanLine(col);
    }
    // N4：黑模块占比偏离 50% 越多扣分越多（每偏离 5% 记 10 分）
    var dark = 0;
    for (var y6 = 0; y6 < size; y6++) for (var x6 = 0; x6 < size; x6++) if (matrix[y6][x6] === 1) dark++;
    var pct = dark * 100 / (size * size);
    score += 10 * Math.floor(Math.abs(pct - 50) / 5);
    return score;
  }

  // ---------------------------------------------------------------- 格式信息位
  // 纠错级别编码（2 位）+ 掩码编号（3 位）= 5 位数据，
  // 再用 BCH(15,5) 加 10 位纠错，最后异或固定掩码 0x5412。
  function formatBits(maskIdx) {
    var data = (0b01 << 3) | maskIdx;   // 纠错级别 L = 01
    var rem = data;
    for (var i = 0; i < 10; i++) {
      rem = (rem << 1) ^ (((rem >> 9) & 1) * 0x537);
    }
    rem &= 0x3FF;
    return ((data << 10) | rem) ^ 0x5412;
  }

  // 版本信息位（版本 >= 7）：6 位版本号 + BCH(18,6) 纠错
  function versionBits(version) {
    var rem = version;
    for (var i = 0; i < 12; i++) {
      rem = (rem << 1) ^ (((rem >> 11) & 1) * 0x1F25);
    }
    rem &= 0xFFF;
    return (version << 12) | rem;
  }

  // ---------------------------------------------------------------- 主入口
  function encodeText(text) {
    var bytes = [];
    for (var i = 0; i < text.length; i++) {
      var code = text.charCodeAt(i);
      if (code < 0x80) bytes.push(code);
      else if (code < 0x800) { bytes.push(0xC0 | (code >> 6), 0x80 | (code & 0x3F)); }
      else if (code < 0x10000) { bytes.push(0xE0 | (code >> 12), 0x80 | ((code >> 6) & 0x3F), 0x80 | (code & 0x3F)); }
      else { bytes.push(0xF0 | (code >> 18), 0x80 | ((code >> 12) & 0x3F), 0x80 | ((code >> 6) & 0x3F), 0x80 | (code & 0x3F)); }
    }
    var version = chooseVersion(bytes.length);
    if (version < 1) throw new Error('数据太长，超过版本 10 容量，请缩短文本');
    var dataCodewords = encodeData(bytes, version);
    // 分块 + RS 纠错 + 交错，得到最终码字序列（数据码字 + 纠错码字）。
    // 注意：必须用 interleave 的输出构建 bits，只放数据码字的话
    // 纠错区会全是 0，扫码枪解不出纠错数据。
    var finalBits = interleave(dataCodewords, version);
    var bits = [];
    finalBits.forEach(function (cw) { for (var k = 7; k >= 0; k--) bits.push((cw >> k) & 1); });

    var best = null;
    for (var mask = 0; mask < 8; mask++) {
      var built = buildMatrix(version, bits);
      placeData(built.matrix, built.size, bits, mask);
      var fb = formatBits(mask);
      // 格式信息写两遍：左上角一份，另一份拆开贴到左下角和右上角。
      // 位序（规范固定）：
      //   第一份：bit0-5 在第 8 列的第 0-5 行，bit6-8 在 (7,8)(8,8)(8,7)，
      //           bit9-14 在第 8 行的第 5-0 列
      //   第二份：bit0-6 竖着贴在第 8 列（size-1 行往下数 7 行），
      //           bit7-14 横着贴在第 8 行（size-8 列往右数 8 列）
      for (var i2 = 0; i2 < 6; i2++) built.matrix[i2][8] = (fb >> i2) & 1;
      built.matrix[7][8] = (fb >> 6) & 1;
      built.matrix[8][8] = (fb >> 7) & 1;
      built.matrix[8][7] = (fb >> 8) & 1;
      for (var i3 = 9; i3 < 15; i3++) built.matrix[8][14 - i3] = (fb >> i3) & 1;
      // 格式信息第二份（位序经参考库反推验证）：
      //   bit0-7 横着贴在第 8 行：bit0 在 col size-1，bit7 在 col size-8（从右往左写）
      //   bit8-14 竖着贴在第 8 列：bit8 在 row size-7，bit14 在 row size-1（从上往下写）
      for (var i4 = 0; i4 < 8; i4++) built.matrix[8][built.size - 1 - i4] = (fb >> i4) & 1;
      for (var i5 = 8; i5 < 15; i5++) built.matrix[built.size - 7 + (i5 - 8)][8] = (fb >> i5) & 1;
      if (version >= 7) {
        var vb = versionBits(version);
        for (var a = 0; a < 6; a++) {
          for (var b = 0; b < 3; b++) {
            var bit = (vb >> (a * 3 + b)) & 1;
            built.matrix[a][built.size - 11 + b] = bit;
            built.matrix[built.size - 11 + b][a] = bit;
          }
        }
      }
      var sc = penalty(built.matrix, built.size);
      if (best === null || sc < best.score) best = { matrix: built.matrix, size: built.size, score: sc, mask: mask };
    }
    return best.matrix;
  }

  return {
    encodeText: encodeText,
    MASK_FNS: MASK_FNS,
    // 调试用：返回该文本的数据区格坐标（placeData 实际会写入的格子）
    debugDataCells: function (text) {
      var bytes = [];
      for (var i = 0; i < text.length; i++) {
        var code = text.charCodeAt(i);
        if (code < 0x80) bytes.push(code);
        else if (code < 0x800) { bytes.push(0xC0 | (code >> 6), 0x80 | (code & 0x3F)); }
        else if (code < 0x10000) { bytes.push(0xE0 | (code >> 12), 0x80 | ((code >> 6) & 0x3F), 0x80 | (code & 0x3F)); }
        else { bytes.push(0xF0 | (code >> 18), 0x80 | ((code >> 12) & 0x3F), 0x80 | ((code >> 6) & 0x3F), 0x80 | (code & 0x3F)); }
      }
      var version = chooseVersion(bytes.length);
      var codewords = encodeData(bytes, version);
      var bits = [];
      codewords.forEach(function (cw) { for (var k = 7; k >= 0; k--) bits.push((cw >> k) & 1); });
      var built = buildMatrix(version, bits);
      var cells = [];
      for (var y = 0; y < built.size; y++) {
        for (var x = 0; x < built.size; x++) {
          if (built.matrix[y][x] === null) cells.push([x, y]);
        }
      }
      return { size: built.size, cells: cells };
    },
  };
})();

// 浏览器与 Node 双端可用（供交叉验证脚本使用）
if (typeof module !== 'undefined' && module.exports) module.exports = QRCode;
