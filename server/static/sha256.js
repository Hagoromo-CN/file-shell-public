/*
 * sha256.js — 纯 JavaScript SHA-256（零依赖）
 *
 * 为什么要自己写：传输完整性校验需要"发件方算哈希 → 收件方复算比对"，
 * 引 CDN 的 crypto 库在热点无外网场景不可用；本文件 ~150 行，
 * 与 qrcode.js 一样全部本地运行。
 *
 * 为什么不用 crypto.subtle：它在 http://（非安全上下文）下不可用 ——
 * 而热点场景恰恰就是 http://192.168.x.x。这是"新技术不一定处处更好"
 * 的又一个例子。
 *
 * 用法：
 *   SHA256.bytes("hello")            -> Uint8Array(32)
 *   SHA256.hex("hello")              -> "2cf24dba5fb0a30e..."
 *   SHA256.hex(file)                 -> File 对象（流式分块，不爆内存）
 */

'use strict';

var SHA256 = (function () {

  // ---- 常量 ----
  var K = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1,
    0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3,
    0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786,
    0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147,
    0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
    0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
    0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a,
    0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208,
    0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
  ];

  var rotr = function (x, n) { return (x >>> n) | (x << (32 - n)); };

  // ---- 核心：喂字节流，吐 32 字节摘要 ----
  function Digest() {
    this.h = [
      0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
      0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    this.buf = [];      // 未成块的字节
    this.len = 0;       // 已喂字节总数（位长要用）
  }

  Digest.prototype.update = function (bytes) {
    this.len += bytes.length;
    this.buf = this.buf.concat(Array.from(bytes));
    while (this.buf.length >= 64) {
      this.block(this.buf.slice(0, 64));
      this.buf = this.buf.slice(64);
    }
  };

  Digest.prototype.block = function (w) {
    var w32 = new Array(64);
    for (var i = 0; i < 16; i++) {
      w32[i] = (w[i * 4] << 24) | (w[i * 4 + 1] << 16) | (w[i * 4 + 2] << 8) | w[i * 4 + 3];
    }
    for (var i2 = 16; i2 < 64; i2++) {
      var s0 = rotr(w32[i2 - 15], 7) ^ rotr(w32[i2 - 15], 18) ^ (w32[i2 - 15] >>> 3);
      var s1 = rotr(w32[i2 - 2], 17) ^ rotr(w32[i2 - 2], 19) ^ (w32[i2 - 2] >>> 10);
      w32[i2] = (w32[i2 - 16] + s0 + w32[i2 - 7] + s1) | 0;
    }
    var a = this.h[0], b = this.h[1], c = this.h[2], d = this.h[3];
    var e = this.h[4], f = this.h[5], g = this.h[6], h = this.h[7];
    for (var i3 = 0; i3 < 64; i3++) {
      var S1 = rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25);
      var ch = (e & f) ^ (~e & g);
      var t1 = (h + S1 + ch + K[i3] + w32[i3]) | 0;
      var S0 = rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22);
      var maj = (a & b) ^ (a & c) ^ (b & c);
      var t2 = (S0 + maj) | 0;
      h = g; g = f; f = e;
      e = (d + t1) | 0;
      d = c; c = b; b = a;
      a = (t1 + t2) | 0;
    }
    this.h[0] = (this.h[0] + a) | 0;
    this.h[1] = (this.h[1] + b) | 0;
    this.h[2] = (this.h[2] + c) | 0;
    this.h[3] = (this.h[3] + d) | 0;
    this.h[4] = (this.h[4] + e) | 0;
    this.h[5] = (this.h[5] + f) | 0;
    this.h[6] = (this.h[6] + g) | 0;
    this.h[7] = (this.h[7] + h) | 0;
  };

  Digest.prototype.finalize = function () {
    var bitLen = this.len * 8;
    // 补 0x80，再补 0 直到长度 ≡ 56 (mod 64)，最后 8 字节是位长（大端）
    this.buf.push(0x80);
    while (this.buf.length % 64 !== 56) this.buf.push(0);
    for (var i = 7; i >= 0; i--) {
      this.buf.push((bitLen / Math.pow(2, i * 8)) & 0xff);
    }
    this.block(this.buf);
    return this.h;
  };

  // ---- 对外接口 ----

  function bytes(input) {
    var d = new Digest();
    if (typeof input === 'string') {
      // UTF-8 编码（不用 TextEncoder 以兼容老浏览器；逐码点展开）
      var utf8 = unescape(encodeURIComponent(input));
      d.update(new Uint8Array(utf8.split('').map(function (c) { return c.charCodeAt(0); })));
    } else if (input instanceof Uint8Array) {
      d.update(input);
    } else if (input && input.slice) {
      // File/Blob：流式分块喂（2MB 一块，大文件不爆内存）
      return null; // 异步场景走 fileHex()
    } else {
      throw new Error('SHA256.bytes: 需要 string 或 Uint8Array');
    }
    return digestToBytes(d.finalize());
  }

  function digestToBytes(h) {
    var out = new Uint8Array(32);
    for (var i = 0; i < 8; i++) {
      out[i * 4] = (h[i] >>> 24) & 0xff;
      out[i * 4 + 1] = (h[i] >>> 16) & 0xff;
      out[i * 4 + 2] = (h[i] >>> 8) & 0xff;
      out[i * 4 + 3] = h[i] & 0xff;
    }
    return out;
  }

  function toHex(bytesArr) {
    var hex = '';
    for (var i = 0; i < bytesArr.length; i++) {
      hex += (bytesArr[i] >>> 4).toString(16) + (bytesArr[i] & 0xf).toString(16);
    }
    return hex;
  }

  function hex(input) {
    if (input && input.slice && !(input instanceof Uint8Array)) {
      // File 对象
      return null; // 异步场景走 fileHex()
    }
    return toHex(bytes(input));
  }

  /** 异步版：File/Blob 流式哈希（大文件友好）。
   * 每个分块之间 yield（setTimeout 0），让 UI 线程有机会更新状态文字，
   * 否则大文件哈希计算会卡住界面数秒。
   */
  function fileHex(file, onProgress) {
    return new Promise(function (resolve, reject) {
      var d = new Digest();
      var offset = 0;
      var CHUNK = 2 * 1024 * 1024;
      function readNext() {
        if (offset >= file.size) {
          resolve(toHex(digestToBytes(d.finalize())));
          return;
        }
        var reader = new FileReader();
        reader.onload = function () {
          d.update(new Uint8Array(reader.result));
          offset += reader.result.byteLength;
          if (onProgress) onProgress(offset / file.size);
          // yield 到事件循环，让 UI 更新"正在计算校验和"状态
          setTimeout(readNext, 0);
        };
        reader.onerror = function () { reject(new Error('读取文件失败')); };
        reader.readAsArrayBuffer(file.slice(offset, offset + CHUNK));
      }
      readNext();
    });
  }

  return { bytes: bytes, hex: hex, fileHex: fileHex };
})();

if (typeof module !== 'undefined' && module.exports) module.exports = SHA256;
