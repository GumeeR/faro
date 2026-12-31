// `with` mete las propiedades de un objeto delante de las variables.
const o = { a: 1, f() { return this === o; }, nested: { b: 2 } };
var a = 'fuera', z = 'z';
with (o) {
  console.log(a, z, f(), nested.b);
  a = 5; z = 'cambiada';
  var created = 'var';
  let own = 'let';
  console.log(own, typeof missing);
}
console.log(o.a, a, z, created, 'created' in o);
with (o) { delete a; console.log(a); a = 'otra vez fuera'; }
console.log(a, 'a' in o);
// Una propiedad que aparece después también cuenta.
const later = {};
with (later) { const r1 = typeof late; later.late = 1; console.log(r1, typeof late, late); }
const arr = [1, 2];
var values = 'variable', keys = 'k', length = 'l';
with (arr) { console.log(typeof values, typeof keys, length, typeof push, join('-')); }
with ({ x: 1, y: 2, [Symbol.unscopables]: { x: true } }) { var x = 'v'; console.log(typeof x, x, y); }
with ({ p: 1 }) with ({ p: 2, q: 3 }) console.log(p, q);
with ('texto') console.log(length, charAt(1), toUpperCase());
try { with (null) { } } catch (e) { console.log(e.name, e.message); }
try { with (undefined) { } } catch (e) { console.log(e.name, e.message); }
const log = [];
const spy = new Proxy({ v: 1 }, {
  get(t, k) { if (typeof k === 'string') log.push('get ' + k); return t[k]; },
  set(t, k, v) { log.push('set ' + k); t[k] = v; return true; },
});
with (spy) { v; v = 2; v += 1; v++; typeof v; typeof nada; }
console.log(log.join('; '));
function make(scope, code) { return new Function('scope', 'with (scope) { return ' + code + '; }')(scope); }
console.log(make({ m: 3, n: 4 }, 'm * n'), make({ list: [3, 1, 2] }, 'list.sort().join()'));
with ({ fn: undefined }) { try { fn(); } catch (e) { console.log(e.message); } }
with ({ get once() { delete this.once; return 'una'; } }) { console.log(once, typeof once); }
var fns = [];
for (const s of [{ n: 1 }, { n: 2 }]) with (s) fns.push(() => n);
console.log(fns.map(f => f()).join());
with ({ g: 1 }) { function g2() { return typeof g; } }
console.log(g2());
