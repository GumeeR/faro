// `super` en métodos de objetos: busca en el prototipo de donde está escrito, no del receptor.
const t = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', `${e.name}: ${e.message}`); }
};
const base = {
  who() { return 'base ' + this.id; },
  get v() { return 'v' + this.id; },
  set v(x) { this.saved = x; },
  data: 5,
  id: 'b',
};
const o = {
  __proto__: base,
  id: 'o',
  who() { return 'o+' + super.who(); },
  read() { return super.v; },
  write(x) { super.v = x; return this.saved; },
  nuevo() { super.fresh = 1; return Object.hasOwn(this, 'fresh') + '' + ('fresh' in base); },
  key(k) { return super[k]; },
  call(k) { return super[k](); },
  miss() { return super.nada; },
  callMiss() { return super.nada(); },
  del() { return delete super.x; },
  arrow() { return (() => super.who())(); },
  incr() { super.data++; return [this.data, base.data].join(); },
  plus() { super.data += 10; return this.data; },
  get g() { return super.v + '!'; },
  async a() { return super.who(); },
  *gen() { yield super.who(); },
  tag() { return super.who`x`; },
  opt() { return super.nada?.() ?? 'nada'; },
  fn: function () { return typeof this; },
};
t('método', () => o.who());
t('get', () => o.read());
t('set', () => o.write(3));
t('propiedad nueva', () => o.nuevo());
t('calculada', () => o.key('data'));
t('llamada calculada', () => o.call('who'));
t('no hay', () => o.miss());
t('llamar a lo que no hay', () => o.callMiss());
t('delete', () => o.del());
t('flecha', () => o.arrow());
t('++', () => o.incr());
t('+=', () => o.plus());
t('en un get', () => o.g);
t('generador', () => [...o.gen()].join());
t('plantilla', () => o.tag());
t('opcional', () => o.opt());
o.a().then(v => console.log('asíncrono', v));
t('prestado', () => { const q = { id: 'q', who: o.who }; return q.who(); });
t('cambiar el prototipo', () => {
  const p = { m() { return super.x; } };
  const before = p.m();
  Object.setPrototypeOf(p, { x: 'nuevo' });
  return [before, p.m()].join();
});
t('prototipo null', () => { const p = { __proto__: null, m() { return super.x; } }; return p.m(); });
t('orden de evaluación', () => {
  const log = [];
  const p = {
    __proto__: { set k(v) { log.push('set'); } },
    m() { super[(log.push('clave'), 'k')] = (log.push('valor'), 1); },
  };
  p.m();
  return log.join();
});
t('clave que cambia el prototipo', () => {
  const p = { __proto__: { x: 1 }, m() { return super[(Object.setPrototypeOf(p, { x: 2 }), 'x')]; } };
  return p.m();
});
t('receptor primitivo', () => {
  const m = { __proto__: { get me() { 'use strict'; return typeof this; } }, m() { 'use strict'; return super.me; } }.m;
  return m.call(5);
});
t('escribir en uno congelado', () => {
  'use strict';
  const p = Object.freeze({ __proto__: {}, m() { super.x = 1; } });
  p.m();
});
t('en clase estática', () => {
  class A { static s() { return 'A.s ' + this.n; } }
  class B extends A { static n = 'B'; static s() { return super.s() + '!'; } }
  return B.s();
});
t('en campo', () => {
  class A { m() { return 'A.m'; } }
  class B extends A { x = super.m(); y = () => super.m() + 2; }
  return new B().x + new B().y();
});
t('en bloque estático', () => {
  class A { static v = 1; }
  class B extends A { static { this.w = super.v + 1; } }
  return B.w;
});
t('super en función suelta', () => eval('(function () { super.x; })'));
t('super() en método', () => eval('({ m() { super(); } })'));
t('en getter de prototipo', () => {
  class A { get x() { return this._x ?? 'sin'; } set x(v) { this._x = v; } }
  class B extends A { get x() { return '<' + super.x + '>'; } set x(v) { super.x = v + v; } }
  const b = new B();
  b.x = 'a';
  return b.x;
});
