class A { }
class B extends A { }
const b = new B();
console.log(
  b instanceof B,
  b instanceof A,
  b instanceof Object,
  {} instanceof A,
  null instanceof Object,
  5 instanceof Number,
  Object.create(null) instanceof Object,
  (() => { }) instanceof Function,
  B instanceof Function,
  [] instanceof Array,
  B.prototype instanceof A,
);
for (const [k, f] of Object.entries({
  número: () => ({}) instanceof 5,
  objeto: () => ({}) instanceof {},
  flecha: () => ({}) instanceof (() => { }),
  'flecha con primitivo': () => 5 instanceof (() => { }),
  'prototype malo': () => { function F() { } F.prototype = 1; return {} instanceof F; },
  'prototype malo con primitivo': () => { function F() { } F.prototype = 1; return 1 instanceof F; },
  nulo: () => ({}) instanceof null,
  'hasInstance no función': () => ({}) instanceof { [Symbol.hasInstance]: 1 },
  'hasInstance null': () => ({}) instanceof Object.assign(function () { }, { [Symbol.hasInstance]: null }),
  'hasInstance': () => ({}) instanceof { [Symbol.hasInstance]: () => 'cierto' },
})) try { console.log(k, f()); } catch (e) { console.log(k, e.name, e.message); }
const bound = B.bind();
console.log(b instanceof bound, new bound() instanceof B);
B.prototype.constructor = 1;
console.log(b instanceof B);
function F() { }
const f = new F();
F.prototype = {};
console.log(f instanceof F, new F() instanceof F);
console.log(
  Function.prototype[Symbol.hasInstance].call(A, b),
  Function.prototype[Symbol.hasInstance].call({}, b),
  Object.getOwnPropertyDescriptor(Function.prototype, Symbol.hasInstance),
);
const px = new Proxy(A, {
  getPrototypeOf() { return Array.prototype; },
  get(t, k) { return k === 'prototype' ? B.prototype : Reflect.get(t, k); },
});
console.log(px instanceof Array, b instanceof px, new Proxy({}, { getPrototypeOf: () => A.prototype }) instanceof A);
class Duck { static [Symbol.hasInstance](o) { return typeof o?.quack === 'function'; } }
console.log({ quack() { } } instanceof Duck, null instanceof Duck, b instanceof class {
  static [Symbol.hasInstance]() { return 1; }
});
