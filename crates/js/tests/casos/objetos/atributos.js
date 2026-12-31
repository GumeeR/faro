const o = {};
Object.defineProperty(o, 'a', { value: 1 });
console.log(Object.getOwnPropertyDescriptor(o, 'a'), o, Object.keys(o));
o.a = 2;
delete o.a;
console.log(o.a);
(function () {
  'use strict';
  for (const f of [
    () => { o.a = 2; },
    () => { delete o.a; },
    () => Object.defineProperty(o, 'a', { value: 2 }),
    () => Object.defineProperty(o, 'a', { value: 1 }),
    () => Object.defineProperty(o, 'a', { enumerable: true }),
    () => Object.defineProperty(o, 'a', { get() { } }),
    () => Object.defineProperty(o, 'a', {}),
    () => Object.defineProperty(o, 'b', { get: 1 }),
    () => Object.defineProperty(o, 'b', { get: undefined, value: 1 }),
    () => Object.defineProperty(o, 'b', { set: 'x' }),
    () => Object.defineProperty(o, 'b', 1),
    () => Object.defineProperty(1, 'b', {}),
    () => Object.defineProperty(o, { toString() { throw new Error('clave'); } }, {}),
  ]) try { f(); console.log('ok'); } catch (e) { console.log(e.name, e.message); }
})();
Object.defineProperty(o, 'w', { value: 1, writable: true });
o.w = 5;
Object.defineProperty(o, 'w', { writable: false });
try { Object.defineProperty(o, 'w', { writable: true }); } catch (e) { console.log(e.message); }
console.log(Object.getOwnPropertyDescriptor(o, 'w'));
Object.defineProperty(o, 'c', { value: NaN });
Object.defineProperty(o, 'c', { value: NaN });
Object.defineProperty(o, 'z', { value: -0 });
try { Object.defineProperty(o, 'z', { value: 0 }); } catch (e) { console.log(e.message); }
const acc = { _v: 1, get v() { return this._v; }, set v(x) { this._v = x * 2; } };
acc.v = 5;
console.log(acc.v, Object.getOwnPropertyDescriptor(acc, 'v'));
Object.defineProperty(acc, 'v', { enumerable: false });
console.log(Object.keys(acc), acc);
Object.defineProperty(acc, 'v', { value: 'dato' });
console.log(Object.getOwnPropertyDescriptor(acc, 'v'));
const ro = { get x() { return 1; } };
ro.x = 5;
console.log(ro.x);
try { (() => { 'use strict'; ro.x = 5; })(); } catch (e) { console.log(e.name, e.message); }
const wo = { set x(v) { } };
console.log(wo.x, wo);
const log = [];
Object.defineProperty({}, 'x', new Proxy({ value: 1 }, {
  has(t, k) { log.push('has ' + String(k)); return k in t; },
  get(t, k) { log.push('get ' + String(k)); return t[k]; },
}));
console.log(log.join());
console.log(Object.getOwnPropertyDescriptors({ a: 1, get b() { return 2; }, [Symbol.for('q')]: 3 }));
const d = Object.defineProperties({}, {
  a: { value: 1, enumerable: true },
  b: { get() { return 7; }, enumerable: true },
});
console.log(d, d.b);
try { Object.defineProperties({}, { a: 1 }); } catch (e) { console.log(e.message); }
console.log(Object.create({ p: 1 }, {
  q: { value: 2, enumerable: true },
}), Object.getOwnPropertyDescriptor([1, 2], 'length'), Object.getOwnPropertyDescriptor('ab', 1), Object.getOwnPropertyDescriptor(Object, 'prototype'), Object.getOwnPropertyDescriptor(globalThis, 'NaN'));
