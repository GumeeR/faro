// La traza de un error de una clase derivada no cuenta sus constructores.
const top = e => e.stack.split('\n').slice(0, 3).map(l => {
  const at = l.lastIndexOf('/');
  return at < 0 ? l : l.slice(0, l.indexOf('(')) + l.slice(at);
}).filter(l => !l.includes('node:')).join(' | ');
class A extends Error { constructor() { super(2); } }
console.log(1, top(new A()));
class B extends Error { constructor() { super(2); this.made = 1; } }
console.log(2, top(new B()));
class C extends Error { x = 1; constructor() { super(2); } }
console.log(3, top(new C()));
class D extends Error { name = 5; constructor() { super(2); } }
console.log(4, top(new D()));
class E extends Error { name = 'E'; constructor() { super(2); } }
console.log(5, top(new E()));
class F extends Error { #p = 1; constructor() { super(2); } }
console.log(6, top(new F()));
class G extends Error { #p() { } constructor() { super(2); } }
console.log(7, top(new G()));
class H extends Error { }
console.log(8, top(new H()));
class I extends Error { x = 1; }
console.log(9, top(new I()));
class J extends A { }
console.log(10, top(new J()));
class K extends A { constructor() { super(); } }
console.log(11, top(new K()));
function L() { return Reflect.construct(Error, ['x'], L); }
console.log(12, top(new L()));
class M extends Error { constructor() { const s = super(2); s.y = 1; } }
console.log(13, top(new M()));
class N extends TypeError { constructor() { super(); } }
console.log(14, top(new N()));
class O { constructor() { this.e = new Error('x'); } }
console.log(15, top(new O().e));
class P extends Error { constructor() { (() => super(2))(); } }
console.log(16, top(new P()));
class Q extends Error { constructor() { super(`${1}`); } }
console.log(17, top(new Q()));
class R extends Error { constructor() { eval('super(3)'); } }
console.log(18, top(new R()));
class S extends Error { constructor(...a) { super(...a); } }
console.log(19, top(new S('x')));
class T extends AggregateError { constructor(...a) { super([1], 'm'); } }
console.log(20, top(new T('x')));
{ let k = class U extends Error { constructor() { super(2); } }; console.log(21, top(new k())); }
function f() { class V extends Error { constructor() { super(2); } } return new V(); }
console.log(22, top(f()));
eval('class W extends Error { constructor() { super(2); } } console.log(23, top(new W()));');
new Function('top', 'class W extends Error { constructor() { super(2); } } console.log(24, top(new W()));')(top);
new Function(
  'top',
  'class W extends Error { constructor() { super(2); this.made = 1; } name = 5; } console.log(25, top(new W()));',
)(top);
class X extends Error { constructor() { super(2); this.made = 1; } set y(v) { } show() { } name = 5; }
console.log(26, top(new X()));
for (let i = 0; i < 1; i++) { class Y extends Error { constructor() { super(2); } } console.log(27, top(new Y())); }
class Z extends Error {
  #q = '1';
  #r() { return this.#q; }
  show() { return [this.#q]; }
  constructor() { super(2); this.made = 1; }
  name = +5;
}
console.log(28, top(new Z()));
