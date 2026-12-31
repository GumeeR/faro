const values = [
  0, 1, -1, 5, -5, 2147483647, -2147483648, 4294967295, 4294967296, 1.9, -1.9, NaN, Infinity, 1e21, '7', null,
];
for (const a of values) console.log(values.map(b => [a & b, a | b, a ^ b, a << b, a >> b, a >>> b].join()).join(' '));
console.log(values.map(a => ~a).join());
console.log(
  1 << 31, 1 << 32, 1 << 33, 1 << -1, -1 >>> 0, -1 >>> 31, -1 >> 31, 2 ** 31 >> 0, 2 ** 31 >>> 0, 0xffffffff >> 0,
  1 >>> 32,
);
let x = 5; x &= 3; x |= 8; x ^= 1; x <<= 4; x >>= 1; x >>>= 1; console.log(x);
let y = -1; y >>>= 0; console.log(y); y <<= 0; console.log(y);
let hash = 5381;
for (const c of 'hola mundo') hash = ((hash << 5) + hash) ^ c.charCodeAt(0);
console.log(hash, hash >>> 0);
let r = 123456789;
const next = () => { r ^= r << 13; r ^= r >>> 17; r ^= r << 5; return r >>> 0; };
console.log([next(), next(), next(), next()].join());
console.log(
  5n & 3n, 5n | 3n, 5n ^ 3n, ~5n, -5n & 3n, -5n | 3n, -5n ^ -3n, 1n << 100n, -1n << 65n, (1n << 100n) >> 98n,
  -5n >> 1n, -1n >> 1000n, 5n << -1n, 5n >> -1n,
);
for (const f of [
  () => 1n & 1, () => 1n >>> 0n, () => 1n << 2, () => ~Symbol(), () => 1n | '1',
]) try { console.log(f()); } catch (e) { console.log(e.name, e.message); }
