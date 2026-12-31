// Llamadas con los argumentos en una lista y con `super`, repetidas hasta que se traducen.
const repeat = (f, n = 300) => { let last; for (let i = 0; i < n; i++) last = f(i); return last; };
const sum = (...all) => all.reduce((a, b) => a + b, 0), wrap = (f) => (...args) => f(...args);
console.log(repeat((i) => sum(...[1, 2, i])), repeat((i) => wrap(sum)(i, 1, 2)), repeat((i) => Math.max(...[i, 5], 7)));
// Más argumentos de los que caben en la pila que hay: tiene que crecer a mitad.
const long = Array.from({ length: 5000 }, (_, i) => i);
console.log(repeat(() => sum(...long), 70), repeat(() => Math.min(...long, -1), 70), repeat((i) => wrap(wrap(sum))(...long, i), 70));
function kept(a, b) { const before = { a }, c = Math.max(...long, b); return [before.a, b, c].join(); }
console.log(repeat((i) => kept(i, 9)));
class A { constructor(x, y) { this.x = x; this.y = y; } sum() { return this.x + this.y; } static make(...a) { return new this(...a); } }
class B extends A { constructor(x) { super(x, 2); this.z = 3; } sum() { return super.sum() + this.z; } }
class C extends B { }
class D extends C { constructor(...a) { super(...a); this.d = a.length; } }
console.log(repeat((i) => new B(i).sum()), repeat((i) => new C(i).sum()), repeat((i) => new D(i, 1, 1)).d, repeat((i) => D.make(i, 1) instanceof A));
console.log(repeat((i) => { const o = new C(i); return [o.constructor.name, Object.keys(o).join()].join(); }));
class E extends Array { constructor(...a) { super(...a); } get last() { return this[this.length - 1]; } }
console.log(repeat((i) => new E(1, 2, i).last), repeat((i) => new E(i % 9).length));
// Errores en cada paso.
const fails = (f) => { try { return f(); } catch (e) { return e.name + ': ' + e.message; } };
class Late extends A { constructor(i) { if (i > 250) this.x = 1; super(i, 1); } }
class Bad extends A { constructor() { super(...[1, 2]); return 5; } }
class Thrower extends A { constructor(i) { super(...(i % 2 ? [i] : lanza(i))); } }
function lanza(i) { throw new RangeError('n' + i); }
console.log(repeat((i) => fails(() => new Late(i).x)), repeat(() => fails(() => new Bad())), repeat((i) => fails(() => new Thrower(i))), repeat((i) => fails(() => new Thrower(i).x), 200));
let target = (...a) => a.length; const go = (...a) => target(...a);
console.log(repeat(() => go(1, 2))); target = 7; console.log(fails(() => go(1))); target = A; console.log(fails(() => go(1)).slice(0, 9));
function deep(...a) { return deep(...a) + 1; } console.log(fails(() => deep(1, 2)).slice(0, 10), repeat((i) => sum(...[i])));
