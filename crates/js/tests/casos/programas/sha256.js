// SHA-256, MD5 y CRC-32: aritmética de 32 bits con desbordamiento.
const utf8 = s => {
  const out = [];
  for (const c of s) {
    const n = c.codePointAt(0);
    if (n < 0x80) out.push(n); else if (n < 0x800) out.push(0xc0 | n >> 6, 0x80 | n & 63); else if (n < 0x10000) out.push(0xe0 | n >> 12, 0x80 | n >> 6 & 63, 0x80 | n & 63); else out.push(
      0xf0 | n >> 18, 0x80 | n >> 12 & 63, 0x80 | n >> 6 & 63, 0x80 | n & 63,
    );
  }
  return out;
};
const hex = (n, bytes = 4) => (n >>> 0).toString(16).padStart(bytes * 2, '0');
const rotr = (x, n) => x >>> n | x << 32 - n, rotl = (x, n) => x << n | x >>> 32 - n;
const K = [], H0 = [];
for (let n = 2, found = 0; found < 64; n++) {
  let prime = true;
  for (let d = 2; d * d <= n; d++) if (n % d === 0) prime = false;
  if (!prime) continue;
  if (found < 8) H0.push((Math.sqrt(n) % 1) * 2 ** 32 | 0);
  K.push((Math.cbrt(n) % 1) * 2 ** 32 | 0); found++;
}
function sha256(text) {
  const bytes = utf8(text), bits = bytes.length * 8, H = [...H0], w = new Array(64);
  bytes.push(0x80); while (bytes.length % 64 !== 56) bytes.push(0);
  for (let i = 7; i >= 0; i--) bytes.push(Math.floor(bits / 2 ** (8 * i)) & 255);
  for (let at = 0; at < bytes.length; at += 64) {
    for (let i = 0; i < 16; i++) w[i] = bytes[at + 4 * i] << 24 | bytes[at + 4 * i + 1] << 16 | bytes[at + 4 * i + 2] << 8 | bytes[at + 4 * i + 3];
    for (let i = 16; i < 64; i++) {
      const a = w[i - 15], b = w[i - 2];
      w[i] = w[i - 16] + (rotr(a, 7) ^ rotr(a, 18) ^ a >>> 3) + w[i - 7] + (rotr(b, 17) ^ rotr(b, 19) ^ b >>> 10) | 0;
    }
    let [a, b, c, d, e, f, g, h] = H;
    for (let i = 0; i < 64; i++) {
      const t1 = h + (rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25)) + (e & f ^ ~e & g) + K[i] + w[i] | 0, t2 = (rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22)) + (a & b ^ a & c ^ b & c) | 0;
      [h, g, f, e, d, c, b, a] = [g, f, e, d + t1 | 0, c, b, a, t1 + t2 | 0];
    }
    [a, b, c, d, e, f, g, h].forEach((x, i) => { H[i] = H[i] + x | 0; });
  }
  return H.map(x => hex(x)).join('');
}
for (const s of ['', 'abc', 'La cigüeña bebía café 😀', 'x'.repeat(1000)]) console.log(sha256(s));
const S = [
  [7, 12, 17, 22], [5, 9, 14, 20], [4, 11, 16, 23], [6, 10, 15, 21],
], T = Array.from({ length: 64 }, (_, i) => Math.floor(Math.abs(Math.sin(i + 1)) * 2 ** 32) | 0);
function md5(text) {
  const bytes = utf8(text), bits = bytes.length * 8;
  let [a0, b0, c0, d0] = [0x67452301, 0xefcdab89 | 0, 0x98badcfe | 0, 0x10325476];
  bytes.push(0x80);
  while (bytes.length % 64 !== 56) bytes.push(0);
  for (let i = 0; i < 8; i++) bytes.push(Math.floor(bits / 2 ** (8 * i)) & 255);
  for (let at = 0; at < bytes.length; at += 64) {
    const m = Array.from(
      { length: 16 },
      (_, i) => bytes[at + 4 * i] | bytes[at + 4 * i + 1] << 8 | bytes[at + 4 * i + 2] << 16 | bytes[at + 4 * i + 3] << 24,
    );
    let a = a0, b = b0, c = c0, d = d0;
    for (let i = 0; i < 64; i++) {
      let f, g;
      switch (i >> 4) {
        case 0: f = b & c | ~b & d; g = i; break;
        case 1: f = d & b | ~d & c; g = (5 * i + 1) % 16; break;
        case 2: f = b ^ c ^ d; g = (3 * i + 5) % 16; break;
        default: f = c ^ (b | ~d); g = 7 * i % 16;
      }
      f = f + a + T[i] + m[g] | 0;
      a = d;
      d = c;
      c = b;
      b = b + rotl(f, S[i >> 4][i % 4]) | 0;
    }
    a0 = a0 + a | 0; b0 = b0 + b | 0; c0 = c0 + c | 0; d0 = d0 + d | 0;
  }
  return [a0, b0, c0, d0].map(x => [6, 4, 2, 0].map(i => hex(x).slice(i, i + 2)).join('')).join('');
}
for (const s of ['', 'abc', 'mensaje largo '.repeat(20)]) console.log(md5(s));
const table = Array.from({ length: 256 }, (_, n) => {
  for (let k = 0; k < 8; k++) n = n & 1 ? 0xedb88320 ^ n >>> 1 : n >>> 1;
  return n >>> 0;
});
const crc = s => hex(~utf8(s).reduce((c, b) => table[(c ^ b) & 255] ^ c >>> 8, -1));
console.log(crc(''), crc('123456789'), crc('ñandú'));
