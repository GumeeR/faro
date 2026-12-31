const t = f => { try { return f(); } catch (e) { return e.name + ': ' + e.message; } };
const mk = () => new Int16Array([5, -3, 8, 0, 8, -100]);
const f = new Float32Array([1.5, NaN, -0, 0, Infinity]), g = new BigInt64Array([3n, -1n, 3n]);
const p = (...a) => console.log(...a);
p(mk().at(0), mk().at(-1), mk().at(6), mk().at(-7), mk().at('1'), mk().at(NaN), mk().at(1.9), g.at(-1));
p(mk().indexOf(8), mk().indexOf(8, 3), mk().indexOf(8, -2), mk().indexOf('8'), mk().indexOf(8.5), mk().indexOf(65544), mk().lastIndexOf(8), mk().lastIndexOf(8, 3), mk().lastIndexOf(8, -3), mk().lastIndexOf(8, undefined), mk().lastIndexOf(5, undefined), mk().lastIndexOf(5, -10), mk().lastIndexOf(8, -0), mk().indexOf());
p(f.indexOf(NaN), f.includes(NaN), f.indexOf(0), f.indexOf(-0), f.lastIndexOf(0), f.lastIndexOf(-0), f.includes(0), f.indexOf(Infinity), f.includes(1.5), f.includes(1.5000001), mk().includes(NaN), f.includes(undefined), f.includes());
p(new Float32Array([0.1]).indexOf(0.1), new Float32Array([0.1]).includes(Math.fround(0.1)), new Float64Array([0.1]).indexOf(0.1), new Float16Array([0.5, 0]).indexOf(-0), new Uint8Array([0, 1]).indexOf(-0));
p(g.indexOf(3n), g.lastIndexOf(3n), g.indexOf(3), g.includes(-1n), g.includes(2n ** 64n - 1n), new BigUint64Array([2n ** 64n - 1n]).includes(-1n), new Uint32Array([4294967295]).indexOf(4294967295), new Uint32Array([4294967295]).indexOf(-1));
p(mk().join(), mk().join(''), mk().join(' - '), f.join(), g.join('|'), new Uint8Array(0).join(), mk().join(null), mk().toString(), String(f), mk().toLocaleString(), new Float64Array([1e21, 1e-7, 0.1]).join());
p(mk().fill(7), mk().fill(7, 2), mk().fill(7, -2), mk().fill(7, 1, 3), mk().fill(7, 3, 1), mk().fill('9', 1, -1), mk().fill(), f.slice().fill(), g.slice().fill(5n, 1), new Uint32Array(5).fill(-1), new Float64Array(3).fill(1.5), new Uint8ClampedArray(2).fill(1000));
p(mk().reverse(), f.slice().reverse(), g.slice().reverse(), new Uint8Array([1, 2, 3]).reverse(), mk().toReversed(), new Uint8Array(0).reverse());
p(mk().copyWithin(0, 2), mk().copyWithin(2, 0), mk().copyWithin(1, 3, 5), mk().copyWithin(-2, 0), mk().copyWithin(0, -2), mk().copyWithin(3, 1, 2), mk().copyWithin(0, 4, 2), g.slice().copyWithin(1, 0));
p(mk().slice(), mk().slice(1), mk().slice(-2), mk().slice(1, 3), mk().slice(3, 1), mk().slice(NaN, Infinity), mk().slice(undefined, undefined), mk().slice('1', '3'));
{ const a = mk(), s = a.subarray(1, 4); s[0] = 77; p(a, s, s.byteOffset, s.buffer === a.buffer, s.subarray(1), s.subarray(1).byteOffset, s.subarray(-1), s.subarray(5), s.subarray(2, 1), s.subarray(0, 100), a.subarray()); }
p(mk().with(0, 1), mk().with(-1, 70000), t(() => mk().with(6, 1)), t(() => mk().with(NaN, 5)), g.with(1, 9n), t(() => g.with(0, 1)));
p(mk().every(x => x > -200), mk().every(x => x > 0), mk().some(x => x > 7), mk().some(x => x > 70), new Uint8Array(0).every(() => false), new Uint8Array(0).some(() => true));
p(mk().find(x => x > 5), mk().findIndex(x => x > 5), mk().findLast(x => x > 5), mk().findLastIndex(x => x > 5), mk().find(x => x > 50), mk().findIndex(x => x > 50), mk().findLastIndex(x => x > 50));
p(mk().map(x => x * 1000), mk().map((x, i) => i), mk().filter(x => x > 0), mk().filter(() => false), g.map(x => x * 2n), t(() => g.map(x => 1)), t(() => mk().map(x => 1n)), f.filter(x => x !== x), f.map(x => x + 0.1));
p(mk().reduce((a, b) => a + b), mk().reduce((a, b) => a + b, 'x'), mk().reduceRight((a, b) => a + ',' + b), t(() => new Uint8Array(0).reduce((a, b) => a)), new Uint8Array(0).reduce((a, b) => a, 5), t(() => new Uint8Array(0).reduceRight((a, b) => a)), g.reduce((a, b) => a + b));
mk().forEach(function (x, i, a) { if (i < 2) p(x, i, a.length, this.k); }, { k: 'this' });
p(mk().forEach(() => 1), [...mk().keys()], [...mk().values()], [...mk().entries()], [...g.entries()]);
p(mk()[Symbol.iterator] === mk().values, Uint8Array.prototype.toString === Array.prototype.toString, mk().values().next(), Object.prototype.toString.call(mk()), Object.prototype.toString.call(mk().values()));
for (const x of new Uint8Array([1, 2])) p(x);
{ const a = new Uint8Array(4); const it = a.values(); p(it.next(), it.next()); a.set([1, 2, 3, 4]); p(it.next(), it.next(), it.next(), it.next()); }
{ const [a, b, ...c] = new Uint8Array([1, 2, 3, 4]); p(a, b, c, Math.max(...new Uint8Array([4, 9, 2]))); p(Math.max.apply(null, new Uint8Array([4, 9, 2])), String.fromCharCode.apply(null, new Uint8Array([72, 105])), String.fromCharCode(...new Uint16Array([72, 105]))); }
for (const bad of [undefined, null, 1, {}, 'x']) p(t(() => mk().map(bad)), t(() => mk().forEach(bad)), t(() => mk().find(bad)), t(() => mk().reduce(bad)));
p(ArrayBuffer.isView(mk()), ArrayBuffer.isView(new DataView(new ArrayBuffer(1))), ArrayBuffer.isView(new ArrayBuffer(1)), ArrayBuffer.isView(), ArrayBuffer.isView([]));
