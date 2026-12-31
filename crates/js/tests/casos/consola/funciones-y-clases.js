// Cómo se ven las funciones, las clases y sus objetos.
function plain() {}
async function later() {}
function* gen() {}
async function* agen() {}
class Empty {}
class Base { static count = 1; static #hidden = 2; #own = 3; pub = 4; }
class Child extends Base { constructor() { super(); this.more = [1]; } get computed() { return 1; } }
console.log(
  plain, later, gen, agen, () => {}, function () {}, async () => {}, Empty, Base, Child, class {},
  class extends Base {},
);
console.log([plain, Empty], { f: plain, C: Child, a: () => {}, m() {}, *g() {}, async n() {} });
console.log(new Empty(), new Base(), new Child(), [new Child()], { c: new Child() });
console.log(Object.assign(plain, { prop: 1, nested: { f: later } }), Object.assign(() => {}, { x: 1 }));
console.log(
  plain.bind(null),
  plain.bind().bind(),
  Math.max,
  Array,
  Array.prototype.push,
  Object.getOwnPropertyDescriptor(Map.prototype, 'size').get,
);
Object.defineProperty(later, 'name', { value: 'renombrada' });
Object.defineProperty(gen, 'name', { value: 5 });
Object.defineProperty(agen, 'name', { value: '' });
console.log(later, gen, agen);
console.log(
  Object.setPrototypeOf(function f() {}, null),
  Object.setPrototypeOf(class K {}, null),
  Object.setPrototypeOf(() => {}, Array.prototype),
);
class Tagged { get [Symbol.toStringTag]() { return 'Etiqueta'; } }
class Same { get [Symbol.toStringTag]() { return 'Same'; } }
console.log(new Tagged(), new Same(), {
  [Symbol.toStringTag]: 'T',
}, Object.create({ [Symbol.toStringTag]: 'P' }), Object.create(null, {
  [Symbol.toStringTag]: { value: 'N' },
}));
console.log(Object.create(Base.prototype), Object.create(Object.create(Base.prototype)), Object.create(Child.prototype, {
  x: { value: 1, enumerable: true },
}));
const orphan = Object.create({ constructor: 'no es una función' });
console.log(orphan, Object.create({}), Object.create(Object.create(null)), Object.create(null));
class Weird {}
Object.defineProperty(Weird.prototype, 'constructor', { value: undefined });
console.log(new Weird(), Reflect.construct(Array, [1, 2], Empty), Reflect.construct(Object, [], Child));
class List extends Array { static get [Symbol.species]() { return Array; } }
console.log(List.of(1, 2), List.from([]), new List(3), List.of(1).map(x => x), Object.assign(List.of(1), { extra: 1 }));
const accessors = {
  get a() { return 1; }, set b(v) {}, get c() { return 1; }, set c(v) {}, ['d e']: 1, 'f-g': 2, 1: 3,
  [Symbol('sím')]: 4, [Symbol()]: 5, ñ: 6,
};
console.log(accessors);
console.log((function () { return arguments; })(1, 'a'), (function () { 'use strict'; return arguments; })(), (() => {
  try { null.x; } catch (e) { return e.constructor; }
})());
console.log(
  globalThis === this, typeof globalThis, Object.prototype, Function.prototype, Array.prototype, Child.prototype,
  Object.getPrototypeOf(gen()),
);
console.log(
  gen(), agen(), later(), new Child()['computed'], Symbol.prototype, Object(Symbol('x')), Object(1n), new Number(-0),
  new String('ab'), new Boolean(false),
);
