// Math con los valores donde se equivocan las implementaciones apresuradas: ceros con signo, NaN, infinitos y límites.
const show = x => (Object.is(x, -0) ? '-0' : String(x));
const special = [
  0, -0, NaN, Infinity, -Infinity, 1, -1, 0.5, -0.5, 1.5, 2.5, -1.5, -2.5, 0.49999999999999994, -0.49999999999999994,
  2 ** 52 + 0.5, 2 ** 53, -(2 ** 53), 1e300, 5e-324, 2147483648.5, 4294967295,
];
for (const name of ['abs', 'ceil', 'floor', 'round', 'trunc', 'sign', 'sqrt', 'fround', 'clz32'])
  console.log(name, special.map(x => show(Math[name](x))).join(' '));
// De las que solo se pueden aproximar, la norma no dice el último bit.
const near = x => (Number.isInteger(x) ? show(x) : String(Number(x.toPrecision(14))));
for (const name of [
  'exp', 'expm1', 'log', 'log10', 'log1p', 'log2', 'sin', 'cos', 'tan', 'asin', 'acos', 'atan', 'sinh', 'cosh', 'tanh',
  'asinh', 'acosh', 'atanh', 'cbrt',
])
  console.log(name, [
    0, -0, NaN, Infinity, -Infinity, 1, -1, 2, -2, 0.5, 5e-324, 1e-10, 1e10, 800, -800,
  ].map(x => near(Math[name](x))).join(' '));
const pairs = [0, -0, 1, -1, 2, -2, 0.5, -0.5, Infinity, -Infinity, NaN, 3];
console.log('pow', pairs.map(a => pairs.map(b => show(a ** b)).join(' ')).join(' | '));
console.log('pow y **', pairs.every(a => pairs.every(b => Object.is(a ** b, Math.pow(a, b)))));
console.log('atan2', pairs.map(a => pairs.map(b => near(Math.atan2(a, b))).join(' ')).join(' | '));
console.log('imul', [
  [2, 3], [-5, 12], [0xffffffff, 5], [0xfffffffe, 5], [2 ** 31, 2], [1.9, 2.9], ['3', '4'], [NaN, 1],
].map(a => Math.imul(...a)).join());
console.log('max y min', [
  [], [1], [1, 2, 3], [NaN, 1], [1, NaN], [0, -0], [-0, 0], ['5', 3], [undefined], [null, -1], [[2], 1],
].map(a => show(Math.max(...a)) + '/' + show(Math.min(...a))).join(' '));
console.log('hypot', [
  [], [3, 4], [-3], [Infinity, NaN], [NaN, 1], [1e200, 1e200], [-0], [1, 2, 3, 4], [1e-200, 1e-200],
].map(a => show(Math.hypot(...a))).join(' '));
console.log(
  Object.getOwnPropertyNames(Math).filter(k => typeof Math[k] === 'number').sort().map(
    k => k + '=' + Math[k],
  ).join(' '),
);
console.log(
  Object.getOwnPropertyNames(Math).filter(k => typeof Math[k] === 'function').sort().map(
    k => k + Math[k].length,
  ).join(' '),
);
const order = [];
Math.max({ valueOf() { order.push('a'); return NaN; } }, { valueOf() { order.push('b'); return 1; } });
Math.hypot({ valueOf() { order.push('c'); return Infinity; } }, { valueOf() { order.push('d'); return 1; } });
console.log(order.join());
for (const f of [
  () => Math.max(1n),
  () => Math.abs(Symbol()),
  () => new Math(),
  () => Math(),
  () => { 'use strict'; Math.PI = 3; },
]) try { console.log(f()); } catch (e) { console.log(e.name, e.message); }
console.log(
  Math.round(-0.2) === 0 && 1 / Math.round(-0.2),
  Math.round(1.005 * 100) / 100,
  Math.round(2 ** 31 - 0.5),
  Math.round(-(2 ** 31) - 0.5),
);
console.log([1, 2, 3, 4, 5].map(x => Math.sumPrecise ? 0 : 0).length, typeof Math.f16round);
const r = Array.from({ length: 1000 }, Math.random); console.log(r.every(x => x >= 0 && x < 1), new Set(r).size > 990);
console.log(
  Math.f16round?.(1.1), Math.f16round?.(65520), Math.f16round?.(65519.99), Math.f16round?.(2 ** -25),
  Math.f16round?.(2 ** -24 * 0.51),
);
