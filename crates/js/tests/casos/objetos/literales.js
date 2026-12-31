const x = 1, y = 'k';
const o = {
  x, y, [y + 1]: 'c', 'con espacio': 1, 2: 'dos', 0x10: 'hex', 1e3: 'mil', .5: 'medio', f() { return this.x; },
  get g() { return this.x + 1; }, set g(v) { this.x = v; }, async af() { }, *gen() { yield 1; }, async *ag() { },
  [Symbol.toStringTag]: 'Etiqueta', get: 1, set: 2, async: 3, static: 4, await: 5, new: 6, class: 7, null: 8, true: 9,
  if: 10,
};
console.log(
  o,
  String(o),
  o.f(),
  o.g,
  o.g = 5, o.x,
  o.f.name,
  o.gen.name,
  Object.getOwnPropertyDescriptor(o, 'g').get.name,
  o.if + o.new,
);
console.log({ a: 1, a: 2, a: 3 }, { a: 1, get a() { return 'g'; } }, { get a() { return 1; }, a: 2 }, {
  get a() { return 1; }, set a(v) { },
}, {
  get() { return 'get'; }, set() { return 'set'; },
}.get(), { get [y]() { return 1; } }.k, { async() { return 1; } }.async(), { 'use strict': 1 }, { 1n: 'big' }, {
  ['a' + 'b']: 1, ['ab']: 2,
});
const log = [];
const k = n => (log.push('k' + n), n), v = n => (log.push('v' + n), n);
({ [k(1)]: v(1), [k(2)]: v(2), ...(log.push('s'), {}), [k(3)]: v(3) });
console.log(log.join());
const s = Symbol('sim');
console.log({
  [s]: function () { },
}[s].name, { [s]: () => { } }[s].name, { [s]() { } }[s].name, {
  ['x' + 1]: () => { },
}.x1.name, { a: (() => { }) }.a.name, { a: (0, () => { }) }.a.name === '', { a: class { } }.a.name, {
  a: class { static name = 'z'; },
}.a.name);
const src = { a: 1, get b() { log.push('get b'); return 2; }, [Symbol.for('z')]: 3 };
Object.defineProperty(src, 'oculta', { value: 1 });
console.log({ ...src, a: 9 }, { a: 9, ...src }, {
  ...null, ...undefined, ...1, ...'ab', ...[7], ...true, ...() => 1,
}, { ...{ __proto__: { h: 1 }, i: 2 } }, Object.getOwnPropertyDescriptor({ ...src }, 'b'));
const self = {};
self.self = self;
console.log({ ...self }.self === self);
console.log({}.toString(), ({}).constructor === Object, { a: { b: { c: { d: 1 } } } }, {
  toString() { return 'yo'; },
} + '');
