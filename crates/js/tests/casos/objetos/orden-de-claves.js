const o = {
  b: 1, 2: 'dos', a: 2, 1: 'uno', [Symbol('s')]: 's', '-1': 'neg', '01': 'cero uno', 4294967294: 'max',
  4294967295: 'más', 1.5: 'x', '': 'vacía',
};
o[0] = 'cero';
o.z = 1;
delete o.b;
o.b = 'otra vez';
console.log(Object.keys(o), Reflect.ownKeys(o), JSON.stringify(o));
for (const k in o) console.log(k);
console.log(o);
const p = {};
for (let i = 30; i >= 0; i--) p[i % 2 ? 'k' + i : i] = i;
console.log(Object.keys(p).join());
const big = {};
for (let i = 0; i < 2000; i++) big['p' + i] = i;
for (let i = 0; i < 2000; i += 3) delete big['p' + i];
for (let i = 0; i < 10; i++) big['q' + i] = i;
const ks = Object.keys(big);
console.log(ks.length, ks[0], ks[1], ks.at(-1), big.p1000, big.p999, big.p1, 'p3' in big);
class A { constructor() { this.x = 1; } get g() { return 1; } }
const a = new A();
a.y = 2;
console.log(Object.keys(a), Object.getOwnPropertyNames(A.prototype), Object.getOwnPropertyNames(A), Object.getOwnPropertyNames(function f(a, b) {}), Object.getOwnPropertyNames(() => 1), Reflect.ownKeys(class {
  static a = 1;
  static 1 = 2;
  static b() {}
  static #c;
}));
