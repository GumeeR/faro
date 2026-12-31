// `super` se busca desde el objeto donde se definió el método, no desde `this`.
const base = {
  hi() { return 'base ' + this.n; }, get v() { return 'v' + this.n; }, set v(x) { this._v = x; }, data: 'd',
};
const o = {
  __proto__: base,
  n: 1,
  hi() { return super.hi() + '!'; },
  get v() { return super.v + '?'; },
  set v(x) { super.v = x * 2; },
  own() { super.data = 'propio'; return [this.data, base.data, super.data]; },
  idx(k) { return super[k]; },
  call() { return super['h' + 'i'](); },
  missing() { return super.nada; },
  has() { return typeof super.nada; },
};
console.log(o.hi(), o.v, (o.v = 5, o._v), o.own(), o.idx('data'), o.call(), o.missing(), o.has());
const borrowed = { n: 2, hi: o.hi };
console.log(borrowed.hi());
Object.setPrototypeOf(o, { hi() { return 'nuevo'; } });
console.log(o.hi());
class A { static s() { return 'A.s' + this.t; } m() { return 'A.m'; } get g() { return 'A.g'; } }
class B extends A {
  static t = 't';
  static s() { return super.s() + 'B'; }
  m() { return (() => super.m())() + (() => () => super.g)()(); }
  static { this.block = super.s(); }
  f = super.m() + 'campo';
  static sf = super.s();
  async am() { return super.m(); }
  *gm() { yield super.m(); }
}
const b = new B();
console.log(B.s(), b.m(), B.block, b.f, B.sf, [...b.gm()]);
b.am().then(v => console.log(v));
try { ({ m() { super.x.y; } }).m(); } catch (e) { console.log(e.message); }
try { ({ m() { super.x(); } }).m(); } catch (e) { console.log(e.message); }
try { ({ m() { delete super.x; } }).m(); } catch (e) { console.log(e.name, e.message); }
try { ({ __proto__: null, m() { return super.x; } }).m(); } catch (e) { console.log(e.name, e.message); }
const counter = { __proto__: { n: 5 }, inc() { super.n++; super.n += 10; super.n ??= 1; return [this.n, super.n]; } };
console.log(counter.inc(), Object.getPrototypeOf(counter).n);
class C { set x(v) { this.log = ['C', v]; } }
class D extends C { set x(v) { super.x = v + 1; } get x() { return 'solo aquí'; } sup() { return super.x; } }
const d = new D();
d.x = 1;
console.log(d.log, d.x, d.sup());
const frozen = Object.freeze({ __proto__: { q: 1 }, set() { 'use strict'; super.q = 2; } });
try { frozen.set(); } catch (e) { console.log(e.name, e.message); }
class P1 { }
class P2 extends P1 { m() { super.newProp = 'en this'; return Object.keys(this); } }
console.log(new P2().m());
console.log(({
  f() { return super.toString === Object.prototype.toString; },
}).f(), ({ f() { return `${super.constructor.name}`; } }).f(), ({
  __proto__: { t(s) { return s.raw[0] + this.z; } },
  z: 'z',
  m() { return super.t`q`; },
}).m());
