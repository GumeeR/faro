// `&&`, `||`, `??`, `?.` y sus asignaciones solo evalúan lo que hace falta.
const log = []; const v = (x, n = String(x)) => (log.push(n), x); const flush = () => log.splice(0).join();
for (const x of [
  0, 1, '', 'a', null, undefined, NaN, false,
]) console.log(v(x) && v('r'), v(x) || v('r'), v(x) ?? v('r'), flush());
console.log(
  v(0) || v(null) || v('c') || v('d'),
  v(1) && v(2) && v(0) && v(3),
  (v(null) ?? v(undefined)) ?? v(4),
  flush(),
);
if (v(0) || v(1) && !v(0)) log.push('sí'); else log.push('no');
if (!(v(1) && v(0))) log.push('no y');
console.log(flush());
const o = {
  a: 0,
  b: null,
  c: 'c',
  get d() { log.push('get d'); return undefined; },
  set d(x) { log.push('set d ' + x); },
};
o.a ||= v(5);
o.a &&= v(6);
o.b ??= v(7);
o.c ??= v(8);
o.c ||= v(9);
o.d ??= v(10);
o.d &&= v(11);
console.log(o.a, o.b, o.c, flush());
let x = null;
x ??= function () {};
console.log(x.name);
let y = 0;
y ||= () => {};
console.log(y.name);
let z = 1;
z &&= class {};
console.log(z.name);
const c = 1; c ||= 2; try { c &&= 2; } catch (e) { console.log(e.message); }
const n = null, u = undefined;
console.log(n?.a, n?.[v('x')], n?.f(v('y')), n?.a.b.c.d(), u?.(v('z')), delete n?.a, flush());
const p = { q: { r() { return this === p.q; }, s: null }, f: null };
console.log(p.q?.r(), p?.q.r(), (p?.q).r(), (p?.q.r)(), p.q.s?.(), p.q.s?.t.u, p.f?.(v('w')), flush());
try { p.q.s.t; } catch (e) { console.log(e.message); }
try { p?.zz.y; } catch (e) { console.log(e.message); }
try { p?.zz(); } catch (e) { console.log(e.message); }
console.log(0?.5:1, true?.5:1, [1]?.[0], 'abc'?.length, (null)?.x === undefined, null?.x?.y ?? 'def');
const fn = { m: { k: 'k', g() { return this?.k; } } };
console.log(fn?.m?.g?.(), fn.m['g']?.(), fn.m?.['g'](), (0, fn.m.g)());
