// 交叉验证第 1 步：用我们的 qrcode.js 生成若干测试文本的矩阵，导出 JSON
'use strict';
const QRCode = require('../server/static/qrcode.js');
const fs = require('fs');

const texts = [
  'http://127.0.0.1:8765',
  'http://192.168.101.107:8765',
  'http://192.168.43.1:8765',
  'http://172.20.10.1:8765',
  'http://192.168.137.1:8765',
  'http://100.112.190.69:8765',
  'http://192.168.2.1:8765',
  'http://192.168.191.1:8765',
];

const out = {};
for (const t of texts) {
  // 重新构建一次拿数据格清单：placeData 只写 matrix[y][x] === null 的格子
  const QRCode = require('../server/static/qrcode.js');
  // encodeText 内部构建，无法直接拿中间态；改为全量重建：复用内部函数不可行，
  // 所以这里通过"最终矩阵减去功能图形"反推太麻烦。
  // 简单方案：临时 monkey-patch 不可行，直接用最终矩阵 + 已知功能图形判断。
  const m = QRCode.encodeText(t);
  out[t] = { size: m.length, matrix: m.map(r => r.join('')) };
  console.log(`${t} -> version ${(m.length - 17) / 4}, size ${m.length}x${m.length}`);
}
fs.writeFileSync(__dirname + '/js_matrices.json', JSON.stringify(out));
console.log('written: js_matrices.json');
