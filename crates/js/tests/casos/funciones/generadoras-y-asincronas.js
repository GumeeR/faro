// Las propiedades de cada clase de función.
function n() { }
function* g() { }
async function a() { }
async function* ag() { }
const f = () => { }, m = { m() { } }.m;
class C { }
for (const [k, x] of Object.entries({ n, g, a, ag, f, m, C })) {
  const d = Object.getOwnPropertyDescriptor(x, 'prototype');
  console.log(k, Object.getOwnPropertyNames(x).join(), d && [
    d.writable, d.enumerable, d.configurable,
  ].join(), Object.prototype.toString.call(x), typeof x, Object.getPrototypeOf(x) === Function.prototype, d && Object.getOwnPropertyNames(d.value).join());
  try { new x(); console.log('se puede construir'); } catch (e) { console.log(e.name, e.message); }
}
const GP = Object.getPrototypeOf(g), AP = Object.getPrototypeOf(a), AGP = Object.getPrototypeOf(ag);
console.log(
  GP[Symbol.toStringTag],
  AP[Symbol.toStringTag],
  AGP[Symbol.toStringTag],
  Object.getPrototypeOf(g.prototype) === GP.prototype,
  GP.prototype === Object.getPrototypeOf(Object.getPrototypeOf(g())),
  Object.getOwnPropertyNames(GP),
  Object.getOwnPropertyNames(GP.prototype),
  Object.getOwnPropertyNames(AGP.prototype),
);
g.prototype.extra = 'e';
console.log(g().extra, g() instanceof g);
g.prototype = null;
console.log(Object.getPrototypeOf(g()) === GP.prototype);
console.log(
  Object.getPrototypeOf(Object.getPrototypeOf(GP.prototype)) === Object.prototype,
  GP.prototype[Symbol.iterator]?.call(5),
  Object.getPrototypeOf(AGP.prototype)[Symbol.asyncIterator].name,
);
console.log(n.caller, n.arguments);
try { (function () { 'use strict'; }).caller; } catch (e) { console.log(e.name, e.message); }
try { f.arguments; } catch (e) { console.log(e.name, e.message); }
console.log(
  Object.getOwnPropertyNames(Function.prototype),
  Object.getOwnPropertyDescriptor(Function.prototype, 'caller'),
);
console.log((() => { }) instanceof Function, a() instanceof Promise);
