const a = { x: 1, f() { return 'a' + this.y; } }, b = { __proto__: a, y: 2 }, c = Object.create(b, {});
console.log(
  c.x, c.f(), Object.getPrototypeOf(c) === b, a.isPrototypeOf(c), b.__proto__ === a, 'x' in c, c.hasOwnProperty('x'),
  Object.hasOwn(b, 'y'),
);
a.x = 5;
console.log(c.x);
b.x = 6;
console.log(c.x);
delete b.x;
console.log(c.x);
c.x = 7;
console.log(a.x, b.x, c.x);
const o = {};
o.__proto__ = 5;
console.log(Object.getPrototypeOf(o) === Object.prototype);
o.__proto__ = null;
console.log(Object.getPrototypeOf(o), o.__proto__, o);
console.log({ '__proto__': a }.x, { ['__proto__']: 1 }, { __proto__() { return 1; } }.__proto__.name);
const __proto__ = { x: 'corto' };
console.log(Object.keys({ __proto__ }), JSON.parse('{"__proto__": 1}').__proto__);
for (const f of [
  () => { const x = {}; x.__proto__ = Object.create(x); },
  () => Object.setPrototypeOf({}, 1),
  () => Object.setPrototypeOf(null, {}),
  () => Object.setPrototypeOf({}),
  () => Object.setPrototypeOf(Object.prototype, {}),
  () => Object.create(),
  () => Object.create(1),
  () => ({}).__proto__.__proto__.x,
  () => Object.getPrototypeOf(null),
]) try { console.log(f()); } catch (e) { console.log(e.name, e.message); }
console.log(
  Object.getPrototypeOf(1) === Number.prototype,
  Object.getPrototypeOf('a') === String.prototype,
  Object.setPrototypeOf(1, null),
);
function F() { this.own = 1; }
F.prototype.m = 'm';
const i1 = new F();
F.prototype = { m: 'nuevo' };
const i2 = new F();
console.log(
  i1.m, i2.m, i1 instanceof F, i2 instanceof F, i1.constructor === F, i2.constructor === Object,
  F.prototype.isPrototypeOf(i2),
);
let n = 0;
const chain = Array.from({ length: 200 }).reduce(p => Object.create(p), { deep: 'sí' });
console.log(chain.deep, chain.nope);
for (const k in chain) n++;
console.log(n);
// Cambiar un prototipo se tiene que notar en los accesos que ya se han hecho muchas veces.
const base = { v: 1 }, mid = Object.create(base), leaf = Object.create(mid);
const read = x => x.v;
let t = 0;
for (let i = 0; i < 100; i++) t += read(leaf);
mid.v = 10;
for (let i = 0; i < 100; i++) t += read(leaf);
delete mid.v;
base.v = 3;
t += read(leaf);
Object.setPrototypeOf(mid, { v: 1000 });
t += read(leaf);
Object.defineProperty(mid, 'v', { get() { return 5e4; }, configurable: true });
t += read(leaf);
leaf.v = 7;
t += read(leaf);
console.log(t);
