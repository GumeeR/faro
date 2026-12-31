// Cómo se ven los prototipos de los objetos predefinidos.
for (const C of [
  Object, Function, Array, String, Number, Boolean, Symbol, BigInt, Error, TypeError, AggregateError, Map, Set,
  WeakMap, WeakSet, WeakRef, FinalizationRegistry, Promise, Iterator,
]) {
  console.log(C.name, C.prototype);
  console.log({ y: C.prototype });
  console.log([C.prototype]);
  console.log({ a: { b: { c: C.prototype } } });
}
const G = Object.getPrototypeOf(function* () { }), A = Object.getPrototypeOf(async function () { }), AG = Object.getPrototypeOf(async function* () { });
console.log(
  G,
  G.prototype,
  Object.getPrototypeOf(G.prototype),
  A,
  AG,
  AG.prototype,
  Object.getPrototypeOf(AG.prototype),
);
console.log([G, G.prototype, A, AG, AG.prototype]);
for (const it of [
  [].values(), new Map().keys(), new Set().values(), ''[Symbol.iterator](), [].values().map(String),
  Iterator.from({ next() { } }),
]) {
  const p = Object.getPrototypeOf(it);
  console.log(it, p, [p], Object.getPrototypeOf(p));
}
console.log(Math, JSON, Reflect, [Math, JSON, Reflect]);
class X { get a() { return 1; } b() { } }
class Y extends X { }
console.log(X.prototype, Y.prototype, [
  X.prototype, Y.prototype,
], { y: Y.prototype }, new X(), new Y(), Object.create(X.prototype), Object.create(new X()));
function F() { }
F.prototype.z = 1;
console.log(F.prototype, new F(), [F.prototype], Object.create(F.prototype));
console.log(
  Object.create(Number.prototype),
  Object.create(new Number(5)),
  Object.create([]),
  Object.create([1, 2]),
  Object.create(Array.prototype),
  Object.create(new Map()),
  Object.create(new Error('x')) instanceof Error,
  Object.create(Error.prototype),
  Object.create(Function.prototype),
  Object.create(() => 1),
  Object.create(Promise.prototype),
  Object.create(Symbol.prototype),
  Object.create(String.prototype),
  Object.create(new String('ab')),
  Object.create(Boolean.prototype),
);
