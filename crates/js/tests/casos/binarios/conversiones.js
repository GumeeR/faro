const kinds = [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float16Array, Float32Array, Float64Array];
const show = v => Object.is(v, -0) ? '-0' : String(v);
const values = [
  0, -0, 1, -1, 0.5, 1.5, 2.5, 3.5, -0.5, -1.5, 127, 128, 129, 200, 254.5, 255, 255.4, 255.5, 256, 257, 300, -128, -129, 32767, 32768, 65535,
  65536, 65537, 2147483647, 2147483648, 4294967295, 4294967296, 4294967297, -2147483648, -2147483649, 1e10, 1e20, -1e20, 2 ** 53, 2 ** 63, 2 ** 64, 2 ** 84,
  NaN, Infinity, -Infinity, 1e-10, 5e-324, 1.7976931348623157e308, 65504, 65519.999, 65520, 0.1, 1 / 3, 2 ** -24, 2 ** -25, 2 ** -25 * 1.0000001,
  6.103515625e-5, 6.1e-5, 3.4028235677973366e38, 3.4028234663852886e38, 1.401298464324817e-45, 7e-46, 16777217, 2049, 2051,
  '12', ' 0x1f ', 'x', '', null, undefined, true, false, [7], [1, 2], {}, { valueOf() { return 3.7; } }, '1e3',
];
for (const K of kinds) {
  const a = new K(1), b = K.of(...values), c = new K(values), d = K.from(values);
  const byIndex = values.map(v => (a[0] = v, show(a[0])));
  console.log(K.name, byIndex.join(' '));
  console.log([...b].map(show).join() === byIndex.join(), [...c].map(show).join() === byIndex.join(), [...d].map(show).join() === byIndex.join());
}
const big = [0n, 1n, -1n, 2n ** 63n, 2n ** 63n - 1n, -(2n ** 63n), 2n ** 64n, 2n ** 64n - 1n, 2n ** 65n + 5n, -(2n ** 65n) - 5n, 10n ** 40n, '12', '0x10', true, false, '', [5n]];
for (const K of [BigInt64Array, BigUint64Array]) {
  const a = new K(1);
  console.log(K.name, big.map(v => (a[0] = v, a[0])).join(' '), new K(big).join());
  for (const v of [1, 1.5, null, undefined, Symbol(), 'x', '1.5', {}]) {
    try { a[0] = v; console.log('?'); } catch (e) { console.log(e.name + ': ' + e.message); }
  }
}
// De cada tipo a cada tipo, por el constructor y por set.
const source = { i: [-129, -1, 0, 1, 127, 128, 255, 256, 65535, 65536, 4294967295], f: [-1.5, -0, 0.5, 1.5, 2.5, 255.5, NaN, Infinity, -1e10, 70000.7, 1e40] };
for (const A of kinds) for (const B of kinds) {
  const from = new A(A.name.startsWith('F') ? source.f : source.i);
  const to = new B(from.length + 1);
  to.set(from, 1);
  console.log(A.name, B.name, [...new B(from)].map(show).join(), [...to].map(show).join() === [0, ...new B(from)].map(show).join());
}
const bu = new BigUint64Array([2n ** 63n, 5n]), bi = new BigInt64Array(bu);
console.log(bi, new BigUint64Array(bi));
// Los octetos.
for (const K of kinds) console.log(K.name, new Uint8Array(new K([1, -2, 258.5]).buffer).toHex());
console.log(new Uint8Array(new BigInt64Array([-2n, 258n]).buffer).toHex());
// Todos los de media precisión, ida y vuelta.
const all = new Uint16Array(65536).map((_, i) => i), half = new Float16Array(all.buffer);
let sum = 0, bad = 0;
for (let i = 0; i < 65536; i++) if (half[i] === half[i]) { sum += half[i] === Infinity || half[i] === -Infinity ? 1 : Math.abs(half[i]); if (new Uint16Array(Float16Array.of(half[i]).buffer)[0] !== i) bad++; }
console.log(sum, bad);
