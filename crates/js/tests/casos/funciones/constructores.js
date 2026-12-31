function P(x) { this.x = x; }
P.prototype.get = function () { return this.x; };
const p = new P(1);
console.log(p, p.get(), p.constructor === P, p instanceof P, Object.keys(p), new P, new P(2).x);
console.log(new (function () {
  this.a = 1;
  return { b: 2 };
})(), new (function () { this.a = 1; return 5; })(), new (function () {
  this.a = 1;
  return null;
})(), new (function () { return function f() { }; })());
function T() { return new.target; }
console.log(T(), new T() instanceof T, (() => {
  try { return new (class { constructor() { this.t = new.target; } })().t.name; } catch (e) { return e; }
})());
function Self() { if (!new.target) return new Self(); this.ok = true; }
console.log(Self(), new Self());
function NoProto() { }
NoProto.prototype = null;
console.log(Object.getPrototypeOf(new NoProto()) === Object.prototype);
NoProto.prototype = 5;
console.log(new NoProto());
console.log(
  Reflect.construct(P, [3], Array) instanceof Array,
  Reflect.construct(P, [3], Array).x,
  Array.isArray(Reflect.construct(Array, [], P)),
  Reflect.construct(Array, [], P) instanceof P,
);
function Late() { } const before = new Late(); Late.prototype.added = 'después'; console.log(before.added);
new new (class { constructor() { return class { constructor() { console.log('doble new'); } }; } })()();
console.log(new Date_().x, new (Date_)().x, new { D: Date_ }.D().x, typeof new Date_);
function Date_() { this.x = 'x'; }
const inst = new class { v = 1; }; console.log(inst.v, new class { constructor(a) { this.a = a; } }(7).a);
let order = []; const arg = n => (order.push(n), n);
try { new (order.push('ctor'), undefined)(arg(1), arg(2)); } catch (e) { console.log(e.message, order.join()); }
function Many(a, b, c, d, e, f) { this.n = arguments.length; this.f = f; }
console.log(new Many(1, 2, 3, 4, 5, 6), new Many(...[1, 2], 3));
function Big() { for (let i = 0; i < 40; i++) this['p' + i] = i; }
const big = [new Big(), new Big(), new Big()];
console.log(big.every(b => b.p39 === 39 && Object.keys(b).length === 40));
function Cond(k) { if (k) this.a = 1; this.b = 2; if (!k) this.a = 3; }
const cs = [];
for (let i = 0; i < 6; i++) cs.push(new Cond(i % 2));
console.log(cs.map(c => Object.keys(c) + ':' + c.a).join());
console.log(
  Object.getOwnPropertyNames(P.prototype),
  P.prototype.constructor === P,
  Object.getOwnPropertyDescriptor(P.prototype, 'constructor').enumerable,
);
