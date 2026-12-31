const log = []; const v = (n, x = n) => (log.push(n), x);
class A extends v('base', Object) {
  static [v('clave estática')] = v('valor estático');
  [v('clave campo')] = v('valor campo');
  [v('clave método')]() { }
  get [v('clave get')]() { return 1; }
  static { v('bloque'); }
  static [v('clave método estático')]() { }
}
log.push('--');
new A();
new A();
console.log(log.splice(0).join(' | '));
try {
  class B { static [v('una')] = 1; [(() => { throw new Error('clave'); })()]; static [v('dos')] = 2; }
} catch (e) { console.log(e.message, log.splice(0).join()); }
class C { [{ toString() { log.push('a texto'); return 'k'; } }] = 1; }
log.push('creada');
new C();
new C();
console.log(log.splice(0).join());
const o = {
  [v('p1')]: v('v1'), [v('p2')]() { }, get [v('p3')]() { return 0; }, ...v('s', { z: 1 }), [v('p4')]: v('v4'),
};
console.log(log.splice(0).join(), Object.keys(o));
const target = {};
v('t', target)[v('k1')] = v('val');
v('f', () => { })(v('a1'), ...v('sp', [1]), v('a2'));
new (v('ctor', class { }))(v('n1'));
console.log(log.splice(0).join());
const { [v('dk1')]: x1 = v('dv1'), [v('dk2')]: x2 = v('dv2') } = v('src', { dk1: 1 });
console.log(log.splice(0).join());
v('i') + v('j', 2) * v('k', 3);
v('c', 0) ? v('sí') : v('no');
v(1) && v(0) || v('fin');
console.log(log.splice(0).join());
let q = {
  get a() {
    log.push('get a');
    return { get b() { log.push('get b'); return 1; }, set b(x) { log.push('set b ' + x); } };
  },
};
q.a.b += v('d', 5);
q.a.b = v('e');
q[v('ka', 'a')][v('kb', 'b')]++;
console.log(log.splice(0).join());
v('arr', [])[v('ix', 0)] = v('r1') + v('r2');
[v('m1'), , v('m2')];
({ a: v('o1'), b: v('o2') });
`${v('q1')}${v('q2')}`;
console.log(log.splice(0).join());
var fnl = (() => { try { return v('ret'); } finally { v('fin'); } })();
console.log(fnl, log.splice(0).join());
delete v('dob', {})[v('dkey')];
typeof v('ty');
void v('vo');
v('l1') in v('l2', {});
v('l3', {}) instanceof v('l4', Object);
console.log(log.splice(0).join());
try { null[v('nulo')]; } catch (e) { console.log(e.message, log.splice(0).join()); }
try { undefined[v('indef')] = v('no se evalúa'); } catch (e) { console.log(e.message, log.splice(0).join()); }
try { undefined.x = v('sí se evalúa'); } catch (e) { console.log(e.message, log.splice(0).join()); }
try { (void 0)(v('arg')); } catch (e) { console.log(e.message, log.splice(0).join()); }
try { ({}).m(v('arg')); } catch (e) { console.log(e.message, log.splice(0).join()); }
