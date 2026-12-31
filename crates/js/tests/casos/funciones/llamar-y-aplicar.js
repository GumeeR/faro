// `call`, `apply` y `bind`.
function who(...args) { return [this?.id ?? this, ...args]; }
const o = { id: 'o' };
console.log(
  who.call(o, 1, 2),
  who.apply(o, [1, 2]),
  who.apply(o),
  who.apply(o, null),
  who.apply(o, { length: 2, 0: 'a' }),
  who.call(5),
  who.call('x'),
);
console.log((function () {
  'use strict';
  return typeof this;
}).call(5), (function () { return typeof this; }).call(5), (function () {
  'use strict';
  return this;
}).call(null), (function () {
  return this === globalThis;
}).call(null));
const b = who.bind(o, 'fijo');
console.log(
  b(1),
  b.call({ id: 'otro' }, 2),
  b.name,
  b.length,
  b.hasOwnProperty('prototype'),
  new (function P(a, b) { this.s = a + b; }).bind(null, 1)(2),
);
class K { constructor(...a) { this.a = a; this.t = new.target.name; } }
const BK = K.bind(null, 1, 2);
console.log(new BK(3), new BK(3) instanceof K, new BK() instanceof BK);
class Sub extends BK.bind() { }
Object.setPrototypeOf(Sub.prototype, K.prototype);
console.log(new Sub(9));
try { BK(); } catch (e) { console.log(e.name, e.message); }
for (const f of [
  () => who.apply(o, 5),
  () => who.apply(o, 'texto'),
  () => Function.prototype.call.call(5),
  () => Function.prototype.bind.call({}),
  () => (5)(),
  () => o.nada(),
  () => ({}).x.y(),
  () => o.id(),
  () => new (() => { })(),
  () => new o.id(),
  () => new (o.m = { m() { } }.m)(),
  () => new Math.max(),
  () => new (async function () { })(),
]) {
  try { console.log(f()); } catch (e) { console.log(e.name, e.message); }
}
console.log(
  Math.max.apply(null, Array.from({ length: 1000 }, (_, i) => i)),
  String.fromCharCode.apply(null, [72, 105]),
  [].concat.apply([], [[1], [2, [3]]]),
);
const unbound = Function.prototype.call.bind(Array.prototype.slice);
console.log(unbound([1, 2, 3], 1), ['a', 'b'].map(Function.prototype.call, String.prototype.toUpperCase));
const log = [];
const logged = { get f() { log.push('leer f'); return function () { log.push('llamar'); }; } };
logged.f(log.push('arg 1'), log.push('arg 2'));
console.log(log.join());
Object.defineProperty(who, 'length', { value: 7 });
console.log(who.bind(null, 1).length);
Object.defineProperty(who, 'length', { value: 'x' });
console.log(who.bind().length);
Object.defineProperty(who, 'length', { value: Infinity });
console.log(who.bind(null, 1).length);
Object.defineProperty(who, 'name', { value: 5 });
console.log(JSON.stringify(who.bind().name));
console.log(Object.getPrototypeOf(Object.setPrototypeOf(function () { }, Array.prototype).bind) === Function.prototype);
