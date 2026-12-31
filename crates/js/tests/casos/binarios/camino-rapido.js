// Los mismos accesos muchas veces, con cambios a mitad: lo que se recuerda de una vuelta no puede servir para la siguiente si algo ha cambiado.
const t = f => { try { return f(); } catch (e) { return e.name + ': ' + e.message; } };
const TA = Object.getPrototypeOf(Uint8Array), original = Object.getOwnPropertyDescriptor(TA.prototype, 'length');
const len = a => a.length, get = (a, i) => a[i], set = (a, i, v) => { a[i] = v; return a[i]; };
const strictSet = (a, i, v) => { 'use strict'; a[i] = v; return a[i]; };
const kinds = [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float16Array, Float32Array, Float64Array];
const show = v => Object.is(v, -0) ? '-0' : String(v);
for (const K of kinds) { const a = new K(3), out = []; for (const v of [1, -1, 300, 1.5, -0, NaN, 4294967295, 1e20, '7', true, null, undefined]) out.push(show(set(a, 1, v)), show(strictSet(a, 2, v))); console.log(K.name, out.join(), a); }
for (const K of [BigInt64Array, BigUint64Array]) { const a = new K(2); console.log(set(a, 0, -1n), set(a, 1, true), t(() => set(a, 0, 1)), t(() => set(a, 5, 1)), set(a, 5, 1n), a); }
const u = new Uint8Array([10, 20, 30]);
for (const i of [0, 2, 3, -1, 1.5, -0, 2.0, 4294967295, 4294967296, 2 ** 53, NaN, Infinity, '1', '-0', '01', true, null, 1e300, -1.5, 2147483648, -2147483648]) console.log(show(i), get(u, i), set(u, i, 5), t(() => strictSet(u, i, 6)), u.join());
for (const k of ['-0', '01', 'true', 'null']) delete u[k];
// length por el mismo sitio con receptores distintos.
const b = new ArrayBuffer(8, { maxByteLength: 16 }), tracking = new Uint8Array(b), fixed = new Uint16Array(b, 0, 3);
const own = new Uint8Array(4); Object.defineProperty(own, 'length', { value: 'propia' });
class Sub extends Uint8Array { get length() { return 'sub ' + super.length; } }
const things = () => [u, tracking, fixed, own, new Sub(2), Object.create(u), Object.create(Uint8Array.prototype), Uint8Array.prototype, [1, 2], 'abc', { length: 9 }, new Float64Array(5), {}, new Proxy(u, {})];
for (let lap = 0; lap < 3; lap++) console.log(things().map(x => String(t(() => len(x)))).join(' | '));
for (const n of [16, 4, 0, 8]) { b.resize(n); console.log(n, len(tracking), len(fixed), get(tracking, 3), get(fixed, 2), set(tracking, 3, n), set(fixed, 2, n)); }
b.transfer(); console.log(len(tracking), len(fixed), get(tracking, 0), set(tracking, 0, 1), strictSet(tracking, 0, 1));
// Se cambia el getter, y después se deja como estaba.
for (let i = 0; i < 4; i++) len(u);
Object.defineProperty(TA.prototype, 'length', { get() { return 'otro'; }, configurable: true }); console.log(len(u), len(own), len(new Uint8Array(2)));
Object.defineProperty(TA.prototype, 'length', original); console.log(len(u), len(u));
Object.defineProperty(TA.prototype, 'length', { value: 'dato', configurable: true }); console.log(len(u));
Object.defineProperty(TA.prototype, 'length', original); console.log(len(u), len(u));
Object.defineProperty(Uint8Array.prototype, 'length', { get() { return 'cercano'; }, configurable: true }); console.log(len(u), len(new Int8Array(3)));
delete Uint8Array.prototype.length; console.log(len(u));
delete TA.prototype.length; console.log(len(u)); Object.defineProperty(TA.prototype, 'length', original); console.log(len(u));
Object.setPrototypeOf(u, { length: 'ajeno' }); console.log(len(u), u[0]); Object.setPrototypeOf(u, null); console.log(len(u), get(u, 0)); Object.setPrototypeOf(u, Uint8Array.prototype); console.log(len(u));
// Escribir ejecuta código y el array cambia por debajo.
{ const r = new ArrayBuffer(4, { maxByteLength: 8 }), a = new Uint8Array(r); for (const n of [2, 8, 0]) console.log(set(a, 3, { valueOf() { r.resize(n); return 9; } }), a); }
// Lo que devuelve la asignación es lo asignado, no lo guardado.
{ const a = new Uint8Array(2); let x = (a[0] = 257), y = (a[9] = 'q'), z = (a[1] += 511), w = a[0]++, v = ++a[5]; console.log(x, y, z, w, v, a); }
// Los mismos accesos con arrays, textos, argumentos y objetos.
(function () { for (const o of [[1, 2], u, 'xy', arguments, { 0: 'o' }, new Float32Array([1.5]), [, 1]]) console.log(get(o, 0), t(() => strictSet(o, 0, 3)), get(o, 0)); })(8, 9);
