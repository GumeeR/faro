// Las flechas toman `this`, `arguments`, `super` y `new.target` de fuera.
const o = {
  v: 'o',
  normal() { return [1].map(() => this.v)[0]; },
  arrow: () => typeof this,
  deep() { return (() => (() => (() => this.v)())())(); },
  args() { return (() => arguments.length)(); },
};
console.log(o.normal(), o.arrow(), o.deep(), o.args(1, 2, 3), o.normal.call({ v: 'otro' }));
const f = () => ({}), g = () => { }, h = () => ({ a: 1 }).a, i = (a, b) => a + b, j = async x => x, k = ([a, b], { c }) => a + b + c;
console.log(f(), g(), h(), i(1, 2), j(1) instanceof Promise, k([1, 2], { c: 3 }));
console.log((() => { }).prototype, (() => { }).hasOwnProperty('arguments'), typeof (() => { }).constructor);
const curry = a => b => c => a + b + c; console.log(curry(1)(2)(3));
const c = () => () => 'dos'; console.log(c()(), (a => a)(5), ((a, b = a) => [a, b])(1), (() => [1, 2, 3])().length);
class A { constructor() { this.v = 1; this.get = () => this.v; } static make() { return (() => new this())(); } }
const { get } = new A(); console.log(get(), A.make().v);
class B extends A {
  constructor() {
    const later = () => super();
    console.log(later() === this);
    this.sup = () => super.toString === Object.prototype.toString;
  }
}
console.log(new B().sup());
function F() { this.t = (() => new.target === F)(); } console.log(new F().t);
const x = a => a ? b => b ? 'ambas' : 'a' : c => 'ninguna'; console.log(x(1)(1), x(1)(0), x(0)(1));
let n = 0; const inc = _ => n++; inc(); inc(); console.log(n); console.log((a => { a = 2; return a; })(1), ((a) => a)
  (3));
const chain = [3, 1, 2].filter(x => x > 1).map(x => x * x).reduce((a, b) => a + b, 0);
console.log(chain);
console.log((async () => { })().constructor.name, typeof (async () => 1)());
(() => { console.log('inmediata'); })();
!function () { console.log('con !'); }();
void function () { console.log('con void'); }();
+(() => console.log('con +'))();
var self = this;
console.log((() => this === self)(), (() => { 'use strict'; return this === self; })());
console.log(((a, b, ...c) => c)(1, 2, 3, 4), (({ length }) => length)('abcd'), (([, b]) => b)('xy'));
