// Campos públicos: cuándo se crean, con qué `this` y con qué nombre.
let n = 0; const next = () => ++n;
class A {
  a = next();
  b = this.a + 1;
  c;
  'd e' = 1;
  [`k${next()}`] = 'calculado';
  7 = 'siete';
  f = () => this.a;
  g = function () { return this === undefined; };
  static s = 'estático';
  static t = this.s + '!';
  static ['u' + 1] = 1;
  static v;
}
const a1 = new A(), a2 = new A();
console.log(a1, a2, A.t, A.u1, 'v' in A, 'c' in a1, a1.f.call(null), Object.keys(A));
console.log(Object.getOwnPropertyDescriptor(a1, 'a'));
class Base { constructor() { this.log = Object.keys(this).join(); } x = 'base x'; }
class Child extends Base {
  x = 'child x';
  y = this.x;
  constructor() { super(); this.after = Object.keys(this).join(); }
}
console.log(new Child());
class WithSetter { set z(v) { console.log('nunca se llama'); } }
class Defines extends WithSetter { z = 5; }
console.log(new Defines().z, Object.hasOwn(new Defines(), 'z'));
class Arr { items = []; add(x) { this.items.push(x); return this; } }
console.log(new Arr().add(1).items, new Arr().items);
class Err { f = (() => { throw new Error('en el campo'); })(); }
try { new Err(); } catch (e) { console.log(e.message); }
try { class Bad { static x = (() => { throw new Error('en el estático'); })(); } } catch (e) { console.log(e.message); }
class Args { a = typeof arguments_; b = (() => typeof this)(); static c = new.target; d = new.target; }
var arguments_ = 1;
console.log(new Args(), Args.c);
try { eval('class X { a = arguments; }'); } catch (e) { console.log(e.name, e.message); }
class Order {
  static a = console.log('1 a');
  static { console.log('2 bloque'); }
  static b = console.log('3 b');
  static [console.log('0 clave')] = 1;
  c = console.log('nunca');
}
console.log(Object.keys(Order));
class Frozen { constructor() { Object.freeze(this); } }
class Sub extends Frozen { x = 1; }
try { new Sub(); } catch (e) { console.log(e.name, e.message); }
class Returns { constructor(o) { return o; } }
class Stamps extends Returns { mark = 'puesto'; }
const target = { t: 1 };
new Stamps(target);
console.log(target);
class NamedFns { arrow = () => { }; ['c' + 1] = () => { }; cls = class { }; 'x y' = function () { }; }
const nf = new NamedFns();
console.log(nf.arrow.name, nf.c1.name, nf.cls.name, nf['x y'].name);
class Asi { a = 1
  b = 2
  static
  c = 3
  get
  d() { return 4; } } console.log(new Asi(), Asi.c, new Asi().d);
  class Ctor { static prototype2 = 1; 'constructor2' = 1; }
  console.log(new Ctor());
  for (const code of [
    'class X { constructor = 1 }',
    'class X { static prototype = 1 }',
    'class X { "constructor" = 1 }',
    'class X { #constructor = 1 }',
    'class X { static constructor = 1 }',
  ]) try { eval(code); console.log('ok', code); } catch (e) { console.log(code, e.name, e.message); }
