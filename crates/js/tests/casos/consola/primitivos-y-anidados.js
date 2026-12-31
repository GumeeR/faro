// El formato de `console.log`, que es el de Node: aquí todo lo que se imprime es la comprobación.
console.log();
console.log('');
console.log('a', 'b', 1, true, null, undefined, 1n, Symbol('x'), -0, [-0], ['a'], { a: 'b' });
console.log('%s %s', 'a', 'b', 'c');
console.log('%d %i %f', '42.5', '42.5', '42.5');
console.log('%j', { a: 1 });
console.log('%o', [1]);
console.log('%O', { a: { b: { c: {} } } });
console.log('%c estilo', 'color: red');
console.log('%% %s', 1);
console.log('%s');
console.log('%x', 1);
console.log('%s', { a: 1 }, [1, 2], () => { }, Symbol('s'), 1n, -0, null, undefined, {
  toString() { return 'mío'; },
}, new Error('e').message, class K { });
console.log('100%', 5);
console.log('a%sb%sc', 1);
console.log(1, '%s', 2);
console.log('%d', {}, '%i', 'x');
console.log('%s', 'a\nb');
console.log('%d', 1n, Symbol());
console.log('%i', 1.9);
console.log('%f', 'x');
console.log([], {}, [[]], [{}], { a: {} }, { a: [] }, [[], [[], [[], [[]]]]]);
console.log([1, 2, 3], ['a', 'b'], [
  1, 'a', null, undefined, true,
], [[1, 2], [3, 4]], [, 1, , , 2, ,], new Array(5), [undefined, ,]);
console.log({
  a: 1, 'b-c': 2, 3: 4, 'ñ': 5, 'con espacio': 6, "comilla'": 7, [Symbol('sim')]: 8, [Symbol()]: 9, _x: 10, $y: 11,
  '1a': 12, a1: 13, '': 14,
});
console.log({ a: { b: { c: { d: 1 } } } }, [[[[1]]]], { a: [{ b: [{ c: 1 }] }] });
console.log([
  'it\'s', "di\"jo", `a'b"c`, 'a\\b', 'a\nb', '\t', '\0', '\x1b', '\u2028', 'é', '😀', '\ud800', 'a`b', `'"\``,
]);
console.log('it\'s\n\ttal cual');
console.log(['x'.repeat(100)], ['x'.repeat(20), 'y'.repeat(70)], {
  a: 'línea1\nlínea2',
  b: 'x'.repeat(30) + '\n' + 'y'.repeat(60),
});
console.log([1.5, -1.5, 1e21, 1e-7, NaN, Infinity], [1n, -5n], [true, false], [
  Symbol('a'), Symbol.iterator, Symbol(),
], [null, undefined]);
console.log(Array.from({ length: 101 }, (_, i) => i));
console.log(Array.from({ length: 7 }, (_, i) => i * 1000), Array.from({ length: 27 }, (_, i) => 'n' + i));
console.log(Array.from({ length: 120 }, (_, i) => 'x'.repeat(i % 5)));
console.log({ long: Array.from({ length: 30 }, (_, i) => i), s: 'x' });
console.log(Object.create(null), Object.create({ a: 1 }), Object.create(Array.prototype), Object.assign(Object.create(null), { x: 1 }), Object.create(class Foo { }.prototype), new (class Bar {
  constructor() { this.x = 1; }
})(), new (class extends Array { })(3), new (class Baz extends Map { })([[1, 2]]));
console.log(
  () => { },
  function () { },
  function named() { },
  class { },
  class A { },
  class B extends Array { },
  async () => { },
  function* g() { },
  async function* ag() { },
  Math.max,
  Object,
  Symbol,
  Object.assign(() => { }, { a: 1 }),
  Object.assign(function f() { }, { b: { c: 1 } }),
);
console.log([() => { }, class Q { static x = 1; }]);
console.log(
  new Number(1),
  new String('ab'),
  new Boolean(true),
  Object(1n),
  Object(Symbol('w')),
  Object.assign(new Number(1), { x: 1 }),
  Object.assign(new String('ab'), { x: 1 }),
  [new String('z')],
);
console.log(
  Math,
  JSON,
  Reflect,
  globalThis === undefined,
  [Math],
  (function () { return arguments; })(1, 2),
  [][Symbol.iterator](),
  new Map([[1, 2]]).entries(),
  new Set([1]).values(),
  ''[Symbol.iterator](),
  (function* () { })(),
);
const c = { nombre: 'c' };
c.yo = c;
c.lista = [c, { c }];
console.log(c);
const x = {}, y = { x };
x.y = y;
console.log([x, y]);
const arr = [];
arr.push(arr);
console.log(arr, { arr });
const m = new Map();
m.set('m', m);
console.log(m);
const st = new Set();
st.add(st);
console.log(st);
