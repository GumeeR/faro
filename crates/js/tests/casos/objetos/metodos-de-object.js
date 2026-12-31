const o = { a: 1, b: 2, c: { d: 3 } };
console.log(
  Object.entries(o),
  Object.values(o),
  Object.fromEntries(Object.entries(o).map(([k, v]) => [k + k, v])),
  Object.fromEntries(new Map([['x', 1]])),
  Object.fromEntries([['a', 1], ['a', 2]]),
  Object.entries('ab'),
  Object.keys(5),
  Object.values([4, 5]),
  Object.entries([, 1]),
);
const t = {};
console.log(Object.assign(
  t, { a: 1 }, null, undefined, { b: 2 }, 'xy', 5, [9],
) === t, t, Object.assign(1, { a: 1 }), Object.assign({
  set a(v) { this.z = v; },
}, { a: 5 }));
for (const f of [
  () => Object.assign(null),
  () => Object.keys(null),
  () => Object.entries(undefined),
  () => Object.fromEntries([1]),
  () => Object.fromEntries([['a', 1], 5]),
  () => Object.assign(Object.freeze({ a: 1 }), { a: 2 }),
  () => Object.assign('a', 'b'),
  () => Object.getOwnPropertyNames(null),
  () => Object.is(),
  () => Object.groupBy([1], null),
]) try { console.log(f()); } catch (e) { console.log(e.name, e.message); }
console.log(
  Object.groupBy([1, 2, 3, 4], x => x % 2 ? 'impar' : 'par'),
  Map.groupBy([1, 2, 3], x => x % 2),
  Object.groupBy('hola', c => c),
  Object.groupBy([], x => x),
);
console.log(
  Object(1), Object('a'), Object(null), Object(undefined), Object(o) === o, new Object(true), Object(Symbol.iterator),
  new Object(o) === o,
);
console.log(o.toString(), Object.prototype.toString.call(null), Object.prototype.toString.call(undefined), ...[
  1,
  'a',
  true,
  [],
  () => 1,
  new Error(),
  new Map(),
  new Set(),
  Symbol(),
  1n,
  Promise.resolve(),
  (function* () { })(),
  JSON,
  Math,
  new Proxy([], {}),
  new Proxy(() => 1, {}),
  (function () { return arguments; })(),
  new WeakMap(),
  new Number(1),
  { [Symbol.toStringTag]: 5 },
  class { },
  { [Symbol.toStringTag]: 'X' },
].map(v => Object.prototype.toString.call(v)));
console.log(o.propertyIsEnumerable('a'), [1].propertyIsEnumerable('length'), 'a'.propertyIsEnumerable(0), o.valueOf() === o, o.toLocaleString(), Object.prototype.toLocaleString.call({
  toString: () => 'ts',
}));
o.__defineGetter__('gg', () => 'g');
o.__defineSetter__('gg', function (v) { this.sv = v; });
o.gg = 4;
console.log(
  o.gg,
  o.sv,
  o.__lookupGetter__('gg')(),
  typeof o.__lookupSetter__('gg'),
  o.__lookupGetter__('a'),
  Object.create(o).__lookupGetter__('gg') !== undefined,
);
try { o.__defineGetter__('x', 1); } catch (e) { console.log(e.message); }
console.log(Object.getOwnPropertyNames(Object).join(), Object.getOwnPropertyNames(Object.prototype).join(), Object.length, Object.name, Object.getOwnPropertySymbols({
  [Symbol('a')]: 1, b: 2,
}));
console.log(
  Object.hasOwn('ab', 1), Object.hasOwn([1], 'length'), Object.is(NaN, NaN), Object.is(0, -0), Object.is({}, {}),
);
try { Object.hasOwn(null, 'a'); } catch (e) { console.log(e.message); }
