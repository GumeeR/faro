const t = f => { try { return f(); } catch (e) { return e.name + ': ' + e.message; } };
console.log(new Uint8Array(), new Uint8Array(undefined), new Uint8Array(0).length, new Uint8Array(2.9), new Uint8Array('2'), new Uint8Array(true), new Uint8Array(-0.5));
console.log(new Uint8Array([1, 2, 3]), new Uint8Array([1, , 3]), new Float32Array([1, , 3]), new Uint8Array(new Set([4, 5])), new Uint8Array({ length: 2, 0: 7, 1: '8' }), new Uint8Array({}));
console.log(new Uint8Array(new Map([[1, 2]])), new Uint8Array('12'), new Uint8Array(new String('123')), new Uint8Array(function (a, b) {}));
const b = new ArrayBuffer(16);
new Uint8Array(b).forEach((_, i, a) => a[i] = i);
console.log(new Uint16Array(b), new Uint16Array(b, 4), new Uint16Array(b, 4, 2), new Uint16Array(b, 16), new Uint32Array(b, 4, undefined), new Uint8Array(b, '3', '2'), new Float64Array(b, 8));
console.log(new Uint8Array(b, undefined, null), new Uint8Array(b, null).length, new Uint8Array(b, 3.9, 1.9));
const u = new Uint16Array(b, 4, 2);
console.log(u.buffer === b, u.byteOffset, u.byteLength, u.length, new Uint8Array(u), new Uint8Array(u).buffer === b, new Uint8Array(u.buffer).length);
// Con un iterador propio y con el de los arrays cambiado.
const arr = [1, 2, 3];
arr[Symbol.iterator] = function* () { yield 9; yield 8; };
console.log(new Uint8Array(arr), Uint8Array.from(arr), new Uint8Array(Object.assign([1, 2], { [Symbol.iterator]: null })), new Uint8Array(Object.assign([1, 2], { [Symbol.iterator]: undefined })));
const typed = new Uint8Array([1, 2]);
typed[Symbol.iterator] = function* () { yield 100; };
console.log(new Uint8Array(typed), Uint8Array.from(typed), [...typed]);
// El array original cambia mientras se convierte.
const changing = [{ valueOf() { changing.length = 0; return 1; } }, 2, 3];
console.log(new Uint8Array(changing));
const like = { length: 3, get 0() { this[2] = 50; return 1; }, 1: 2, 2: 3 };
console.log(new Uint8Array(like));
// Herencia.
class Vec extends Float32Array { constructor(...a) { super(...a); this.tag = 'v'; } get sum() { return this.reduce((a, b) => a + b, 0); } }
const v = new Vec([1, 2, 3.5]);
console.log(v, v.sum, v.map(x => x * 2), v.slice(1).sum, v.subarray(1) instanceof Vec, Vec.from([1, 2]), Vec.of(5).tag, v.length, Object.prototype.toString.call(v), Vec.BYTES_PER_ELEMENT);
class Fields extends Uint8Array { x = 1; static y = 2; 0 = 5; }
console.log(t(() => new Fields(2)), t(() => new Fields(0)));
class Named extends Uint8Array { NaN = 1; }
console.log(t(() => new Named(2)));
console.log(Reflect.construct(Uint8Array, [2], Int8Array) instanceof Int8Array, Reflect.construct(Uint8Array, [[200]], Int8Array)[0], Reflect.construct(Uint8Array, [2], Object));
function F() {} F.prototype = null;
console.log(Object.getPrototypeOf(Reflect.construct(Uint8Array, [2], F.bind())) === Uint8Array.prototype, Object.getPrototypeOf(Reflect.construct(Uint8Array, [2], F)) === Uint8Array.prototype);
console.log(Object.getPrototypeOf(Int8Array) === Object.getPrototypeOf(Float64Array), Object.getPrototypeOf(Int8Array.prototype) === Object.getPrototypeOf(Int8Array).prototype);
// from y of.
console.log(Uint8Array.from('123'), Uint8Array.from([1, 2, 3], x => x * 2), Uint8Array.from({ length: 3 }, (_, i) => i * i), Uint8Array.from(new Set([1, 2]), function (x) { return x + this.k; }, { k: 10 }), Uint8Array.of(), Uint8Array.of(1, 256, '3'));
console.log(Float64Array.from([1.5, 'x', null]), BigInt64Array.from([1n, '2'], x => x), t(() => BigInt64Array.from([1])), Uint8Array.from(5), Uint8Array.from(true));
const log = [];
Uint8Array.from({ [Symbol.iterator]() { log.push('iter'); let i = 0; return { next() { log.push('next'); return { done: i++ > 1, value: i }; }, return() { log.push('return'); } }; } }, x => { log.push('map ' + x); return x; });
console.log(log.join());
log.length = 0;
t(() => Uint8Array.from.call(function (n) { log.push('new ' + n); return new Uint16Array(n + 1); }, { get length() { log.push('length'); return 2; }, get 0() { log.push('0'); return 1; }, get 1() { log.push('1'); return 2; } }, x => { log.push('map'); return x; }));
console.log(log.join());
console.log(t(() => Uint8Array.from.call(function (n) { return new Uint16Array(n - 1); }, [1, 2])), t(() => Uint8Array.of.call(function (n) { return new Uint16Array(n - 1); }, 1, 2)), t(() => Uint8Array.of.call(function (n) { return new BigInt64Array(n); }, 1)));
console.log(t(() => Uint8Array.from.call(Uint16Array, [1000])), t(() => Array.from.call(Uint8Array, [1, 2])), t(() => Array.of.call(Uint8Array, 1, 2)));
