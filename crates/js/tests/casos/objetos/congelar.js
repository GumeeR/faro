const cases = {
  vacío: () => ({}),
  datos: () => ({ a: 1, b: { c: 2 } }),
  lista: () => [1, 2],
  función: () => () => 1,
  acceso: () => ({ get a() { return 1; } }),
  cadena: () => new String('ab'),
};
for (const [name, make] of Object.entries(cases)) for (const m of ['preventExtensions', 'seal', 'freeze']) {
  const o = make();
  console.log(name, m, Object[m](o) === o, Object.isExtensible(o), Object.isSealed(o), Object.isFrozen(o));
}
const f = Object.freeze({ a: 1, n: { x: 1 } });
f.a = 2;
f.b = 1;
delete f.a;
f.n.x = 2;
console.log(f);
(function () {
  'use strict';
  for (const g of [
    () => { f.a = 2; },
    () => { f.b = 2; },
    () => { delete f.a; },
    () => { Object.setPrototypeOf(f, null); },
    () => { Object.setPrototypeOf(f, Object.prototype); },
    () => { f.__proto__ = {}; },
    () => Object.defineProperty(f, 'q', { value: 1 }),
  ]) try { g(); console.log('ok'); } catch (e) { console.log(e.name, e.message); }
})();
for (const v of [
  1, 'a', null, undefined, true,
]) console.log(
  Object.freeze(v), Object.isFrozen(v), Object.isExtensible(v), Object.isSealed(v), Object.seal(v),
  Object.preventExtensions(v),
);
const s = Object.seal({ a: 1 });
s.a = 9;
delete s.a;
s.z = 1;
console.log(s);
const e = Object.preventExtensions({ a: 1 });
delete e.a;
e.a = 1;
console.log(e, Object.isFrozen(e), Object.isSealed(e));
const child = Object.create(f);
child.a = 5;
console.log(child.a, Object.keys(child));
Object.defineProperty(child, 'a', { value: 6 });
console.log(child.a);
try { (() => { 'use strict'; Object.create(f).a = 1; })(); } catch (x) { console.log(x.message); }
