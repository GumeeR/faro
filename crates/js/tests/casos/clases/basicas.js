class Point {
  constructor(x, y) { this.x = x; this.y = y; }
  add(o) { return new Point(this.x + o.x, this.y + o.y); }
  get length() { return Math.hypot(this.x, this.y); }
  set length(v) { const k = v / this.length; this.x *= k; this.y *= k; }
  static origin() { return new this(0, 0); }
  static #count = 0;
  static create(...a) { Point.#count++; return new Point(...a); }
  static get count() { return Point.#count; }
  toString() { return `(${this.x}, ${this.y})`; }
  ['calc' + 'ulado']() { return 'c'; }
  *[Symbol.iterator]() { yield this.x; yield this.y; }
  'con espacios'() { return 'e'; }
  42() { return 'n'; }
}
const p = new Point(3, 4);
console.log(p, `${p}`, p.length, p.add(p), Point.origin(), [...p], p.calculado(), p['con espacios'](), p[42]());
p.length = 10;
console.log(p, Point.count, Point.create(1, 2), Point.count);
console.log(
  typeof Point,
  Point.name,
  Point.length,
  Object.getOwnPropertyNames(Point),
  Object.getOwnPropertyNames(Point.prototype),
  Object.keys(Point.prototype),
);
console.log(
  Object.getOwnPropertyDescriptor(Point, 'prototype'),
  Object.getOwnPropertyDescriptor(Point.prototype, 'add').enumerable,
  Point.prototype.constructor === Point,
);
for (const f of [
  () => Point(),
  () => Point.call({}),
  () => Point.prototype.add(),
  () => new p.add(),
  () => { class A { constructor() { } } A.prototype = {}; 'use strict'; },
  () => { 'use strict'; Point.prototype = {}; },
  () => { 'use strict'; p.length2 = 1; Object.freeze(p).x = 2; },
  () => { 'use strict'; class R { get r() { return 1; } } new R().r = 2; },
]) {
  try { f(); console.log('ok'); } catch (e) { console.log(e.name, e.message); }
}
const Anon = class { }; const Named = class Inner { static me = Inner; };
console.log(Anon.name, Named.name, Named.me === Named, typeof Inner);
console.log(new (class { constructor() { return { otro: 1 }; } })(), new (class { constructor() { return 5; } })());
class Empty { } console.log(new Empty(), new Empty().constructor === Empty, Empty.prototype);
console.log((class {
  static static() { return 'static'; }
  static get get() { return 'get'; }
  static async() { return 'async'; }
  get() { return 1; }
  set() { return 2; }
  static;
  get;
  set;
  async;
}).static());
class G {
  get a() { return 'a'; }
  static set a(v) { console.log('set a', v); }
  get 'b c'() { return 'bc'; }
  get 5() { return 5; }
  get [Symbol.toStringTag]() { return 'Etiqueta'; }
}
G.a = 1;
console.log(new G().a, new G()['b c'], new G()[5], String(new G()));
