// `name` y `length` de todas las clases de función, y de dónde sale el nombre cuando no lo tienen escrito.
const show = (...fns) => console.log(fns.map(f => `${JSON.stringify(f.name)}/${f.length}`).join(' '));
function decl(a, b) { }
const arrow = a => a, expr = function (a, b, c) { }, named = function other() { }, cls = class { constructor(a) { } }, named2 = class Other { };
show(decl, arrow, expr, named, cls, named2);
let assigned;
assigned = () => { };
let paren;
paren = (() => { });
var o = {
  m() { }, get g() { return 1; }, p: () => { }, 'con espacios': () => { }, 5: () => { }, ['c' + 1]: () => { },
  async am() { }, *gm() { },
};
show(assigned, paren, o.m, o.p, o['con espacios'], o[5], o.c1, o.am, o.gm);
const { d1 = () => { }, x: d2 = function () { } } = {}, [d3 = class { }] = [];
show(d1, d2, d3);
const s = Symbol('desc'), empty = Symbol(), os = {
  [s]: () => { },
  [empty]: () => { },
  [Symbol.iterator]() { },
  get [s + '' ? 'k' : 'j']() { return 0; },
};
show(os[s], os[empty], os[Symbol.iterator]);
console.log(Object.getOwnPropertyDescriptor(o, 'g').get.name, Object.getOwnPropertyDescriptor(class {
  static set st(v) { }
}, 'st').set.name);
show(decl.bind(), decl.bind(null, 1), decl.bind(null, 1, 2, 3), (() => { }).bind(), expr.bind().bind());
let a1, a2, a3; a1 ??= () => { }; a2 ||= function () { }; a3 = a3 || (() => { });
show(a1, a2, a3);
const member = {}; member.f = () => { }; member['g'] = function () { };
show(member.f, member.g);
show(
  () => { }, function () { }, new Function('a', ''), Function.prototype, class { }, async () => { }, function* () { },
);
show((a, b = 1) => 0, (...a) => 0, (a, ...b) => 0, ({ a }) => 0, (a = 1, b) => 0);
show(
  Array.prototype.push,
  Object.defineProperty,
  Math.max,
  Promise,
  Map,
  Symbol,
  parseInt,
  [][Symbol.iterator],
  Object.getOwnPropertyDescriptor(Map.prototype, 'size').get,
  Object.getOwnPropertyDescriptor(Array, Symbol.species).get,
  Symbol.prototype[Symbol.toPrimitive],
);
class A {
  m() { }
  static s() { }
  #p() { }
  static #sp() { }
  get x() { return 1; }
  f = () => { };
  static g = function () { };
  #h = () => { };
  names() { return [this.#p.name, A.#sp.name, this.f.name, this.#h.name, A.g.name]; }
}
console.log(new A().names(), A.prototype.m.name, A.s.name, A.name);
class B { static name = 'propio'; } class C { static name() { } } class D { static get name() { return 'getter'; } }
console.log(
  B.name,
  typeof C.name,
  D.name,
  Object.getOwnPropertyNames(class { }),
  Object.getOwnPropertyNames(class Q { }),
);
console.log(
  Object.getOwnPropertyDescriptor(decl, 'name'),
  Object.getOwnPropertyDescriptor(decl, 'length'),
  Object.getOwnPropertyDescriptor(decl, 'prototype'),
);
decl.name = 'no cambia';
delete decl.name;
console.log(JSON.stringify(decl.name));
Object.defineProperty(decl, 'name', { value: 'sí' });
console.log(decl.name, decl);
export_ = { default: () => { } };
show(export_.default);
show({ __proto__: () => { } }.__proto__ ?? decl, { '__proto__'() { } }.__proto__);
const wrapped = { f: function () { } ?? 1, g: (0, function () { }) }; show(wrapped.f, wrapped.g);
for (const [f = () => { }] of [[]]) show(f);
(function (p = () => { }) { show(p); })();
