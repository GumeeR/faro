// Cómo se llaman en una traza los métodos cuya clave es un símbolo.
const first = f => { try { f(); } catch (e) { console.log(e.stack.split('\n')[1].trim()); } };
const s = Symbol('sim'), e = Symbol(''), n = Symbol();
function t() { throw new Error('x'); }
const o = {
  [s]() { throw new Error(); },
  [e]() { throw new Error(); },
  [n]() { throw new Error(); },
  get [Symbol.iterator]() { throw new Error(); },
  x: { [s]: function () { throw new Error(); } },
  y: { [s]: () => { throw new Error(); } },
  z: { [s]: function named() { throw new Error(); } },
  '[w]'() { throw new Error(); },
  'a b'() { throw new Error(); },
};
first(() => o[s]());
first(() => o[e]());
first(() => o[n]());
first(() => o[Symbol.iterator]);
first(() => o.x[s]());
first(() => o.y[s]());
first(() => o.z[s]());
first(() => o['[w]']());
first(() => o['a b']());
class C {
  [s]() { throw new Error(); }
  static [s]() { throw new Error(); }
  get [e]() { throw new Error(); }
  [Symbol.toPrimitive]() { throw new Error(); }
}
first(() => new C()[s]());
first(() => C[s]());
first(() => new C()[e]);
first(() => +new C());
first(() => { const p = { q: o[s] }; p.q(); });
first(() => { const p = { [n]: o[s] }; p[n](); });
first(() => { const p = { [n]: o['a b'] }; p[n](); });
const m = { ['c' + 1]() { throw new Error(); }, [Symbol.for('r')]: class { static k() { throw new Error(); } } };
first(() => m.c1());
first(() => m[Symbol.for('r')].k());
