// De qué se puede heredar y de qué no.
const t = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', `${e.name}: ${e.message}`); }
};
t('null', () => {
  class C extends null { static x = 1; }
  return [Object.getPrototypeOf(C) === Function.prototype, Object.getPrototypeOf(C.prototype), C.x].join();
});
t('new de null', () => { class C extends null { } new C(); });
t('new de null con constructor', () => {
  class C extends null { constructor() { return Object.create(C.prototype); } }
  return new C() instanceof C;
});
t('null: this', () => { class C extends null { constructor() { this.x = 1; } } new C(); });
for (const [name, base] of Object.entries({
  undefined: undefined, número: 5, objeto: {}, flecha: () => { }, método: { m() { } }.m,
  asíncrona: async function () { }, generadora: function* () { }, símbolo: Symbol('s'), texto: 'x', Math,
})) t('extends ' + name, () => { class C extends base { } });
t('prototype que no es objeto', () => { function F() { } F.prototype = 5; class C extends F { } });
t('prototype null', () => {
  function F() { this.a = 1; }
  F.prototype = null;
  class C extends F { }
  return [new C().a, Object.getPrototypeOf(C.prototype)].join();
});
t('prototype undefined', () => { const F = (function () { }).bind(); class C extends F { } });
t('ligada con prototype', () => {
  const F = (function () { this.b = 1; }).bind();
  F.prototype = { p: 2 };
  class C extends F { }
  const c = new C();
  return [c.b, c.p].join();
});
t('función', () => {
  function F(x) { this.x = x; }
  F.prototype.get = function () { return this.x; };
  F.s = 's';
  class C extends F { constructor() { super(5); } }
  return [new C().get(), C.s, new C() instanceof F].join();
});
t('expresión', () => {
  let n = 0;
  const f = () => (n++, class { v = n; });
  class C extends f() { }
  return [new C().v, new C().v, n].join();
});
t('proxy', () => {
  const log = [];
  const P = new Proxy(class { }, {
    get(o, k) { log.push(String(k)); return Reflect.get(o, k); },
    construct(o, a, nt) { log.push('construct'); return Reflect.construct(o, a, nt); },
  });
  class C extends P { }
  new C();
  return log.join();
});
t('mezcla', () => {
  const M = B => class extends B { hi() { return 'hola ' + super.hi(); } };
  class A { hi() { return 'A'; } }
  class C extends M(M(A)) { }
  return new C().hi();
});
t('cambiar de padre', () => {
  class A { constructor() { this.who = 'A'; } }
  class B { constructor() { this.who = 'B'; } }
  class C extends A { }
  Object.setPrototypeOf(C, B);
  return new C().who;
});
t('padre que ya no es constructor', () => { class C extends Object { } Object.setPrototypeOf(C, Math); new C(); });
t('devolver un objeto', () => {
  class A { constructor() { return { fake: 1 }; } }
  class B extends A { x = 2; }
  const b = new B();
  return [b instanceof B, JSON.stringify(b)].join();
});
t('devolver una primitiva desde la derivada', () => {
  class A { }
  class B extends A { constructor() { super(); return 5; } }
  new B();
});
t('devolver undefined', () => {
  class A { }
  class B extends A { constructor() { super(); return undefined; } }
  return new B() instanceof B;
});
t('devolver una primitiva desde la base', () => {
  class A { constructor() { return 5; } }
  return new A() instanceof A;
});
t('sin super', () => { class A { } class B extends A { constructor() { } } new B(); });
t('sin super pero con objeto', () => {
  class A { }
  class B extends A { constructor() { return {}; } }
  return typeof new B();
});
t('super dos veces', () => {
  let n = 0;
  class A { constructor() { n++; } }
  class B extends A { constructor() { super(); try { super(); } catch (e) { this.e = e.message; } } }
  return [new B().e, n].join();
});
t('super en una flecha', () => {
  class A { constructor() { this.a = 1; } }
  class B extends A { constructor() { const f = () => super(); f(); this.b = this.a + 1; } }
  return new B().b;
});
t('super condicional', () => {
  class A { }
  class B extends A { constructor(x) { if (x) super(); } }
  new B(1);
  new B(0);
});
t('super en argumentos', () => {
  class A { constructor(x) { this.x = x; } }
  class B extends A { constructor() { super(super(1).x + 1); } }
  new B();
});
t('super con propagación', () => {
  class A { constructor(...a) { this.n = a.length; } }
  class B extends A { constructor() { super(...[1, 2], ...'ab', 5); } }
  return new B().n;
});
t('constructor implícito', () => {
  class A { constructor(...a) { this.a = a; } }
  class B extends A { }
  class C extends B { }
  return new C(1, 2, 3).a.join();
});
t('constructor implícito con iterador roto', () => {
  class A { constructor(...a) { this.n = a.length; } }
  class B extends A { }
  const old = Array.prototype[Symbol.iterator];
  Array.prototype[Symbol.iterator] = () => { throw new Error('no se usa'); };
  try { return new B(1, 2).n; } finally { Array.prototype[Symbol.iterator] = old; }
});
t('this en super(this)', () => { class A { } class B extends A { constructor() { super(this); } } new B(); });
t('typeof this antes', () => { class A { } class B extends A { constructor() { typeof this; super(); } } new B(); });
t('finally', () => {
  class A { }
  class B extends A { constructor() { try { throw 1; } catch { super(); } finally { this.f = 1; } } }
  return new B().f;
});
t('en un bucle', () => {
  class A { }
  class B extends A { constructor() { for (let i = 0; i < 2; i++) if (i) super(); this.ok = 1; } }
  return new B().ok;
});
t('new.target', () => {
  class A { constructor() { this.nt = new.target.name; } }
  class B extends A { }
  return [new A().nt, new B().nt, Reflect.construct(A, [], Array).nt].join();
});
t('abstracta', () => {
  class Shape { constructor() { if (new.target === Shape) throw new TypeError('abstracta'); } }
  class Sq extends Shape { }
  new Sq();
  new Shape();
});
