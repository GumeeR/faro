// Cómo se llama y cómo se escribe una clase.
const t = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', `${e.name}: ${e.message}`); }
};
class Decl { }
const Expr = class { }, Named = class Inner { static self = Inner.name; };
const o = { a: class { }, b: class B { }, ['c' + 1]: class { }, [Symbol('s')]: class { }, d: [class { }][0] };
console.log(
  Decl.name,
  Expr.name,
  Named.name,
  Named.self,
  o.a.name,
  o.b.name,
  o.c1.name,
  o[Object.getOwnPropertySymbols(o)[0]].name,
  JSON.stringify(o.d.name),
  JSON.stringify((class { }).name),
  typeof Inner,
);
const [arr = class { }] = [], { p = class { } } = {};
let assigned;
assigned = class { };
let chained = assigned;
const paren = (class { });
console.log(
  arr.name, p.name, assigned.name, chained.name, paren.name, ((x = class { }) => x.name)(), ({ x: class { } }).x.name,
);
t('static name', () => class { static name = 'puesto'; }.name);
t('static name()', () => typeof class X { static name() { } }.name);
t('static get name', () => class X { static get name() { return 'get'; } }.name);
t('nombre en una variable', () => { const v = class { static name = 'propio'; }; return v.name; });
t('descriptor', () => JSON.stringify([
  Object.getOwnPropertyDescriptor(Decl, 'name'),
  Object.getOwnPropertyDescriptor(Decl, 'length'),
  Object.getOwnPropertyDescriptor(Decl, 'prototype'),
]));
t('orden', () => Reflect.ownKeys(class Z { static b() { } static a = 1; static 1 = 2; }).join());
t('length', () => [
  class { constructor(a, b = 1, c) { } }.length,
  class { }.length,
  class extends Decl { constructor(...r) { super(); } }.length,
].join());
t(
  'constructor en prototype',
  () => JSON.stringify(
    Object.getOwnPropertyDescriptor(Decl.prototype, 'constructor'),
  ) + (Decl.prototype.constructor === Decl),
);
t('sin new', () => Decl());
t('sin new con nombre raro', () => (class { })());
t('call', () => Named.call({}));
t('apply', () => Reflect.apply(Expr, null, []));
t('ligada sin new', () => Decl.bind()());
t('new de una ligada', () => new (Decl.bind())() instanceof Decl);
t('constante por dentro', () => { class K { static m() { K = 1; } } K.m(); });
t('variable por fuera', () => {
  let K = class Q { static m() { return typeof Q; } };
  const old = K;
  K = 1;
  return old.m() + K;
});
t('tdz', () => { new Later(); class Later { } });
t('tdz en extends', () => { class S extends S { } });
t('tdz en clave', () => { class S { [S.name]() { } } });
t('en campo estático ya está', () => { class S { static me = S; } return S.me === S; });
t('redeclarar', () => eval('class R { } class R { }'));
t('bloque', () => { { class In { } } return typeof In; });
class Src /* uno */ { // dos
  constructor ( a ) { }
  static  s ( ) { }
  get   g ( ) { return 1 }
  async  * ag ( ) { }
  #p ( ) { }
  'q w' ( ) { }
  [ 'z' + 1 ] ( ) { }
  x = 1 }
console.log(String(Src));
console.log([
  Src.s,
  Object.getOwnPropertyDescriptor(Src.prototype, 'g').get,
  Src.prototype.ag,
  Src.prototype['q w'],
  Src.prototype.z1,
].map(String).join('\n'));
console.log(String(class{}), String(class extends Src{ }), String(Object.getOwnPropertyDescriptor(class {
  static set  v ( x ) { }
}, 'v').set));
t('no enumerables', () => Object.keys(Src.prototype).length + Object.keys(Src).length);
t('estricta', () => { class S { m() { undeclaredInClass = 1; } } new S().m(); });
t('this suelto', () => { class S { m() { return this; } } return (0, new S().m)(); });
t('prototype fija', () => { 'use strict'; Decl.prototype = {}; });
t('métodos sin prototype', () => 'prototype' in Src.s);
t('new de un método', () => new Src.s());
t('punto y coma', () => { class S { ; ; a() { } ; b = 1 ; } return new S().b; });
t('claves especiales', () => {
  class S {
    static() { return 1; }
    get() { return 2; }
    set() { return 3; }
    async() { return 4; }
    static static() { return 5; }
    static get get() { return 6; }
    static async async() { }
    'constructor'() { }
  }
  const s = new S();
  return [s.static(), s.get(), s.set(), s.async(), S.static(), S.get].join();
});
t('campos especiales', () => {
  class S { static; get; set = 1; async = 2; static static = 3; static async; }
  return [Object.keys(new S()), Object.keys(S)].join('|');
});
