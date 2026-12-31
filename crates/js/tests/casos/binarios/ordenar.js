const t = f => { try { return f(); } catch (e) { return e.name + ': ' + e.message; } };
const kinds = [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float16Array, Float32Array, Float64Array];
let seed = 12345;
const random = () => (seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648;
for (const K of kinds) for (const n of [0, 1, 2, 3, 10, 200]) {
  const a = K.from({ length: n }, () => (random() - 0.5) * 2 ** (K.BYTES_PER_ELEMENT * 8 - 1 > 20 ? 33 : 17));
  const s = a.toSorted(), r = a.slice().sort((x, y) => y - x);
  let ok = true;
  for (let i = 1; i < n; i++) ok &&= s[i - 1] <= s[i] && r[i - 1] >= r[i];
  console.log(K.name, n, ok, s.join() === r.toReversed().join(), n <= 10 ? s.join() : s[0] + '..' + s[n - 1], s.reduce((x, y) => x + y, 0) === r.reduce((x, y) => x + y, 0) || 'suma');
}
const show = a => [...a].map(v => Object.is(v, -0) ? '-0' : String(v)).join();
for (const K of [Float16Array, Float32Array, Float64Array]) {
  const a = new K([NaN, 1, -0, 0, -Infinity, Infinity, -1.5, NaN, 0, -0, -2]);
  console.log(show(a.toSorted()), show(a.sort((x, y) => x - y)), show(a.sort()));
}
{ const a = new Float64Array(3); new BigUint64Array(a.buffer).set([0xfff8000000000001n, 0x3ff0000000000000n, 0xfff0000000000000n]); console.log(show(a.sort())); }
console.log(new BigInt64Array([5n, -3n, 2n ** 62n, 0n, -(2n ** 63n)]).sort(), new BigUint64Array([5n, -3n, 2n ** 62n, 0n]).sort(), new BigInt64Array([5n, -3n, 9n]).sort((a, b) => a < b ? 1 : -1), t(() => new BigInt64Array([5n, -3n]).sort((a, b) => a - b)));
// Qué se compara y en qué orden.
for (const n of [2, 3, 4, 5, 8, 13]) for (const method of ['sort', 'toSorted']) {
  const log = [];
  const a = Uint8Array.from({ length: n }, () => random() * 50);
  const r = a[method]((x, y) => { log.push(x + ':' + y); return x - y; });
  console.log(method, a.join(), r.join(), log.join(' '));
}
// Funciones incoherentes.
const a = new Uint8Array([3, 1, 2, 5, 4, 9, 7]);
console.log(a.toSorted(() => 0), a.toSorted(() => 1), a.toSorted(() => -1), a.toSorted(() => NaN), a.toSorted((x, y) => x < y), a.toSorted((x, y) => x > y), a.toSorted(() => undefined), a.toSorted(() => '1'), a.toSorted((x, y) => ({ valueOf: () => y - x })));
console.log(t(() => a.toSorted(() => { throw new Error('no'); })), t(() => a.toSorted(() => 1n)), t(() => a.toSorted(() => Symbol())), a, t(() => a.sort(null)), t(() => a.sort({})), a.toSorted(undefined));
{ const b = a.slice(); let k = 0; t(() => b.sort((x, y) => { if (++k > 4) throw 1; return x - y; })); console.log(b); }
{ const b = a.slice(); b.sort((x, y) => { b.fill(0); return x - y; }); console.log(b); }
{ const b = new Uint8Array(new ArrayBuffer(7, { maxByteLength: 9 })); b.set(a); b.sort((x, y) => { b.buffer.resize(4); return x - y; }); console.log(b); b.buffer.resize(9); console.log(b); }
{ const b = a.slice(); t(() => b.sort((x, y) => { if (!b.buffer.detached) b.buffer.transfer(); return x - y; })); console.log(b); }
