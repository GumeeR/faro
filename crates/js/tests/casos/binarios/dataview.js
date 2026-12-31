const t = f => { try { return f(); } catch (e) { return e.name + ': ' + e.message; } };
const b = new ArrayBuffer(16), d = new DataView(b), hex = () => new Uint8Array(b).toHex();
const names = ['Int8', 'Uint8', 'Int16', 'Uint16', 'Int32', 'Uint32', 'Float16', 'Float32', 'Float64', 'BigInt64', 'BigUint64'];
for (const n of names) for (const little of [undefined, true, 0, 'x']) {
  const values = n.startsWith('Big') ? [1n, -2n, 0x0102030405060708n, 2n ** 70n + 3n] : [1, -2, 258.5, 1e10, NaN, '7', -0];
  console.log(n, little, values.map(v => { new Uint8Array(b).fill(0xaa); const r = d['set' + n](3, v, little); return [hex().slice(4, 24), String(d['get' + n](3, little)), String(d['get' + n](3)), r].join(' '); }).join(' | '));
}
new Uint8Array(b).set([0x80, 0x7f, 0xff, 0x00, 0x3c, 0x7c, 0x00, 0xfc, 1, 2, 3, 4, 5, 6, 7, 8]);
for (const n of names) console.log(n, [0, 1, 2, 5, 8].map(i => String(d['get' + n](i)) + ' ' + String(d['get' + n](i, true))).join(' ; '));
for (const i of [undefined, '1', 1.9, -0.5, null, NaN, 15, 16, -1, 9, 1e20, Infinity, {}, 1n, Symbol()]) console.log(t(() => d.getUint8(i)), t(() => d.getFloat64(i)), t(() => d.setInt16(i, 5)));
const v = new DataView(b, 4, 6);
console.log(v.byteLength, v.byteOffset, v.buffer === b, v.getUint8(0), t(() => v.getUint8(6)), t(() => v.getUint32(3)), v.getUint32(2), new DataView(b, 16).byteLength, new DataView(b, 3).byteLength, new DataView(b, 2, undefined).byteLength, new DataView(b, 2, null).byteLength);
class D extends DataView { x() { return this.getInt8(0); } } console.log(new D(b).x(), new D(b, 14), Object.prototype.toString.call(d), Object.keys(d), (d[0] = 5, d[0]), d.getUint8(0));
console.log(new DataView(new SharedArrayBuffer(2)), t(() => new DataView(new Uint8Array(1))), t(() => new DataView()));
{ const r = new ArrayBuffer(4, { maxByteLength: 8 }), all = new DataView(r), rest = new DataView(r, 2), fixed = new DataView(r, 1, 2); r.resize(8); all.setUint32(4, 0xdeadbeef); console.log(all.byteLength, rest.byteLength, fixed.byteLength, rest.getUint32(2).toString(16)); r.resize(2); console.log(all.byteLength, rest.byteLength, t(() => fixed.byteLength), t(() => fixed.getInt8(0)), t(() => rest.getInt8(0))); r.resize(1); console.log(t(() => rest.byteLength), t(() => rest.byteOffset)); r.resize(3); console.log(rest.byteLength, fixed.byteLength); }
// El prototipo de new.target cambia el búfer.
{ const r = new ArrayBuffer(4, { maxByteLength: 8 }); const nt = new Proxy(function () {}, { get(o, k) { if (k === 'prototype') r.resize(1); return Reflect.get(o, k); } }); console.log(t(() => Reflect.construct(DataView, [r, 2], nt)), t(() => (r.resize(4), Reflect.construct(DataView, [r, 0, 3], nt)))); }
