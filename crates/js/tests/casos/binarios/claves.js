const t = f => { try { return f(); } catch (e) { return e.name + ': ' + e.message; } };
const strict = body => t(() => Function('a', '"use strict"; ' + body)(new Uint8Array([1, 2, 3])));
const keys = [0, 2, 3, -1, '0', '-0', '1', '01', '1.0', '1.5', '-1', '1e0', '1e21', '1e+21', '100000000000000000000', '1000000000000000000000', '4294967294', '4294967295', '4294967296', 'NaN', 'Infinity', '-Infinity', '+0', '', ' ', 'x', '0x1', '1e-7', '0.0000001', '0.000001', '9007199254740993', '-', 'N', 'Info', '-x', 1.5, -0, NaN, 2 ** 40, 1n, Symbol.iterator];
Uint8Array.prototype[5] = 'no'; Uint8Array.prototype['-0'] = 'no'; Uint8Array.prototype['1.5'] = 'no'; Uint8Array.prototype.NaN = 'no'; Uint8Array.prototype['01'] = 'sí'; Object.prototype.Infinity = 'no';
for (const k of keys) {
  const a = new Uint8Array([1, 2, 3]);
  const before = [typeof a[k] === 'function' ? 'f' : a[k], k in a, Object.hasOwn(a, k), t(() => delete a[k])];
  a[k] = 9;
  const after = [a[k], a.join(), Object.keys(a).join()];
  const b = new Uint8Array([1, 2, 3]);
  const defined = [t(() => Reflect.defineProperty(b, k, { value: 8, writable: true, enumerable: true, configurable: true })), b[k], Object.keys(b).join()];
  const child = Object.create(new Uint8Array([1, 2, 3]));
  const c1 = [typeof child[k] === 'function' ? 'f' : child[k], k in child];
  child[k] = 7;
  const c2 = [child[k], Object.hasOwn(child, k), Object.getPrototypeOf(child).join()];
  console.log(String(k), before, after, defined, c1, c2);
}
const direct = [];
for (let i = 0; i < 3; i++) { const o = i === 1 ? new Uint8Array(2) : Object.create(Uint8Array.prototype); direct.push(o.NaN, o.Infinity, 'NaN' in o); o.NaN = i; direct.push(o.NaN, Object.keys(o).join()); }
console.log(direct);
delete Uint8Array.prototype[5]; delete Uint8Array.prototype['-0']; delete Uint8Array.prototype['1.5']; delete Uint8Array.prototype.NaN; delete Uint8Array.prototype['01']; delete Object.prototype.Infinity;
for (const body of ['a[0] = 5; return a', 'a[9] = 5; return a', 'a["-0"] = 5; return a', 'a["1.5"] = 5; return a', 'a.x = 5; return a', 'delete a[0]', 'return delete a[9]', 'return delete a["-0"]', 'delete a.length; return a.length', 'a.length = 5', 'a.buffer = 5', 'a.constructor = 5; return a.constructor', 'Object.preventExtensions(a); a[0] = 7; a[8] = 1; a.y = 1', 'a[0] = Symbol()', 'a[9] = Symbol()', 'a["-0"] = 1n', 'a[0] += 5; a[1]++; a[2] **= 9; return a'])
  console.log(body, '=>', strict(body));
const a = new Uint8Array([1, 2, 3]);
console.log(Object.getOwnPropertyDescriptor(a, 0), Object.getOwnPropertyDescriptor(a, 3), Object.getOwnPropertyDescriptor(a, '-0'), Object.getOwnPropertyDescriptor(a, 'length'), Object.getOwnPropertyDescriptors(a));
for (const d of [{ value: 5 }, { value: 5, writable: false }, { enumerable: false }, { configurable: false }, { enumerable: true, configurable: true, writable: true }, {}, { get() {} }, { set: undefined }, { value: '7' }, { value: 1n }])
  console.log(t(() => Reflect.defineProperty(a, 1, d)), t(() => Object.defineProperty(a, 1, d)), a.join());
a.b = 1; a[Symbol('s')] = 2; a.a = 3;
console.log(Reflect.ownKeys(a), Object.entries(a), Object.values(a), { ...a }, Object.assign({}, a), JSON.stringify(a), JSON.stringify({ a: new Float32Array([1.5, NaN]) }));
for (const k in a) console.log(k, typeof k);
for (const k in new Uint8Array(2)) console.log(k);
// Reflect.set con otro receptor.
{ const o = {}, u = new Uint8Array(2), w = new Uint8Array(2);
  console.log(Reflect.set(u, 0, 5, o), o, u, Reflect.set(u, 9, 5, o), o, Reflect.set(u, '-0', 5, o), o, Reflect.set(o, 0, 6, u), u, Reflect.set({}, 5, 6, u), u, Reflect.set({}, '1.5', 6, u), Reflect.set(u, 1, 300, w), u, w, Reflect.set(u, 1, 300, 5), Reflect.set(u, 0, 1, Object.freeze([0]))); }
console.log(Reflect.get(a, 0, 5), Reflect.get(Object.create(a), 1), Reflect.has(Object.create(a), 5));
// Un array corriente con uno de estos por prototipo.
{ const arr = [1, , 3]; Object.setPrototypeOf(arr, new Uint8Array([7, 8, 9, 10])); console.log(arr[1], arr[3], arr[4], arr.length, 1 in arr, 7 in arr); arr[1] = 5; arr[3] = 6; arr[9] = 1; console.log(Object.keys(arr), arr.length, Object.getPrototypeOf(arr)); }
{ const pr = new Proxy(new Uint8Array([1, 2]), {}); console.log(pr[0], pr['-0'], t(() => pr.length), pr.b, (pr[1] = 9, pr[1]), Object.keys(pr), t(() => pr.fill(1))); }
for (const f of [Object.isExtensible, Object.isFrozen, Object.isSealed]) console.log(f.name, f(new Uint8Array(1)), f(Object.preventExtensions(new Uint8Array(1))), f(Object.preventExtensions(new Uint8Array(0))));
with (new Uint8Array([4, 5])) { console.log(length, typeof NaN, BYTES_PER_ELEMENT); }
