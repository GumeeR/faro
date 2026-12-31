const t = f => { try { return f(); } catch (e) { return e.name + ': ' + e.message; } };
const info = b => [b.byteLength, b.maxByteLength, b.resizable, b.detached].join('/');
const full = (n, o) => { const b = new ArrayBuffer(n, o); new Uint8Array(b).forEach((_, i, a) => a[i] = i + 1); return b; };
console.log([undefined, null, 0, 1, 2.9, '3', NaN, -0.9, true, [4]].map(n => t(() => info(new ArrayBuffer(n)))));
console.log([undefined, {}, { maxByteLength: undefined }, { maxByteLength: 5 }, { maxByteLength: '9' }, 5, null, { maxByteLength: null }].map(o => t(() => info(new ArrayBuffer(4, o)))));
const b = full(6);
for (const args of [[], [1], [1, 3], [-2], [-3, -1], [4, 2], [0, 100], [NaN], ['1', '2'], [1, undefined], [10], [-100, 2]]) console.log(args, new Uint8Array(b.slice(...args)).join());
{ const r = full(4, { maxByteLength: 8 }); console.log(info(r), r.resize(8), new Uint8Array(r), r.resize(2), r.resize(6), new Uint8Array(r), r.resize('3'), info(r), r.resize(), info(r), r.slice().resizable, t(() => r.resize(9)), t(() => b.resize(6))); }
{ const x = full(4), y = x.transfer(); console.log(info(x), info(y), new Uint8Array(y)); const z = y.transfer(6); console.log(info(y), new Uint8Array(z)); const w = z.transfer(2); console.log(new Uint8Array(w), t(() => z.transfer()), t(() => z.slice()), t(() => new Uint8Array(z)), info(w.transfer(0))); }
{ const x = full(4, { maxByteLength: 8 }); const y = x.transfer(), z = y.transferToFixedLength(); console.log(info(x), info(y), info(z), t(() => x.resize(1)), info(full(4, { maxByteLength: 8 }).transfer(8)), t(() => full(4, { maxByteLength: 8 }).transfer(9)), info(full(4, { maxByteLength: 8 }).transferToFixedLength(9)), t(() => full(4).transfer(-1)), t(() => full(4).transfer({ valueOf() { throw 'x'; } }))); }
{ const x = full(4); const u = new Uint8Array(x), d = new DataView(x), it = u.values(); it.next(); x.transfer(); console.log(u.length, u[0], u.byteOffset, 0 in u, u.buffer === x, (u[0] = 5, u[0]), t(() => it.next()), t(() => d.getInt8(0)), t(() => [...u]), Object.keys(u), JSON.stringify(u), t(() => u.constructor === Uint8Array)); }
const s = new SharedArrayBuffer(4), g = new SharedArrayBuffer(4, { maxByteLength: 8 });
console.log([s, g].map(x => [x.byteLength, x.maxByteLength, x.growable].join('/')), g.grow(6), g.byteLength, t(() => g.grow(5)), g.grow(6), t(() => g.grow(9)), t(() => s.grow(4)), s.slice(1, 3), Object.prototype.toString.call(s), 'detached' in s, 'transfer' in s);
{ const u = new Uint8Array(g), f = new Uint8Array(g, 1, 2); console.log(u.length, (g.grow(8), u.length), f.length, u.buffer === g, new Uint8Array(u).buffer instanceof ArrayBuffer, u.slice().buffer instanceof ArrayBuffer, u.subarray(1).buffer === g, u.map(() => 1)); }
class Mine extends ArrayBuffer { get double() { return this.byteLength * 2; } }
console.log(new Mine(3).double, new Mine(3).slice(1) instanceof Mine, new Mine(4).transfer() instanceof Mine, Object.prototype.toString.call(new Mine(1)));
{ const x = new ArrayBuffer(0, { maxByteLength: 4096 }); let ok = true; for (let i = 0; i <= 4096; i += 7) { x.resize(i); const u = new Uint8Array(x); if (i) ok &&= u[i - 1] === 0; u.fill(1); } console.log(ok, new Uint8Array(x).every(v => v === 1)); }
