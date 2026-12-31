// Qué es `this` según cómo se llame.
function sloppy() { return this === globalThis ? 'global' : typeof this; }
function strict() { 'use strict'; return this === undefined ? 'undefined' : typeof this; }
const o = { sloppy, strict, inner: { strict } };
console.log(
  sloppy(), strict(), o.sloppy(), o.strict(), (0, o.strict)(), (o.strict)(), o['strict'](), o?.strict(), (o?.strict)(),
  o.inner.strict(), (1, 2, o).strict(),
);
let f; console.log((f = o.strict)(), (true && o.strict)(), (o.strict || 1)(), [strict][0](), `${[sloppy][0]()}`);
Number.prototype.me = function () { 'use strict'; return typeof this; };
Number.prototype.you = function () { return typeof this; };
console.log((5).me(), (5).you(), 5..me()); delete Number.prototype.me; delete Number.prototype.you;
class C { m() { return this; } static s() { return this === C; } f = this; }
const { m } = new C();
console.log(m(), C.s(), new C().f instanceof C, (0, C.s)());
const getter = { v: 1, get g() { return this.v; } };
const child = Object.create(getter, { v: { value: 2 } });
console.log(getter.g, child.g);
console.log([1, 2].map(strict), [1].map(strict, 'arg'), [1].map(sloppy, 'arg'), Array.from([1], strict, null), new Map([[1, 1]]).forEach(function () {
  console.log(this === undefined || this === globalThis);
}));
const tagged = { t(s) { return this === tagged; } };
console.log(tagged.t`x`, (function () { return (function () { 'use strict'; return this; })(); }).call(o));
console.log([strict].map(g => g())[0], (function () { return [sloppy()]; }).call(5)[0]);
const bound = strict.bind(null);
console.log(bound(), new (function () { this.k = typeof this; })().k);
setter = { set x(v) { this.y = v + 1; } };
setter.x = 1;
console.log(setter.y);
console.log(eval('this') === this, (function () { return eval('this'); }).call(o) === o);
