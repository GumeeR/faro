// Las funciones de Math con varios argumentos y las que tienen resultado exacto.
const attempt = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', e.name + ':', e.message); }
};
attempt('hypot', () => [
  Math.hypot(), Math.hypot(3), Math.hypot(-3), Math.hypot(3, 4), Math.hypot(1, 2, 2), Math.hypot(-0),
  Math.hypot(NaN, 1), Math.hypot(NaN, -Infinity), Math.hypot(1e200, 1e200 * 0.75), Math.hypot(3e-200, 4e-200),
  Math.hypot('3', [4]),
]);
attempt('max', () => [
  Math.max(), Math.max(1, 3, 2), Math.max(NaN, 1), Math.max(1, 'x'), Math.max(-0, 0), Math.max(0, -0),
  Math.max(-0, -0), Math.max(null, -1), Math.max([2], '3'),
]);
attempt('min', () => [
  Math.min(), Math.min(1, 3, 2), Math.min(1, NaN), Math.min(0, -0), Math.min(-0, 0), Math.min(true, 2),
  Math.min(undefined),
]);
const log = [];
const spy = (name, value) => ({ valueOf() { log.push(name); return value; } });
attempt('todos se convierten', () => [
  Math.max(spy('a', NaN), spy('b', 1)),
  Math.min(spy('c', NaN), spy('d', 1)),
  Math.hypot(spy('e', Infinity), spy('f', NaN)),
  log.join(''),
]);
attempt('un símbolo', () => Math.max(1, Symbol()));
attempt('un BigInt', () => Math.max(1, 2n));
attempt('atan2', () => [
  Math.atan2(0, 0), Math.atan2(0, -0), Math.atan2(-0, 0), Math.atan2(-0, -0), Math.atan2(0, 1), Math.atan2(-0, 1),
  Math.atan2(1, 0), Math.atan2(-1, 0), Math.atan2(Infinity, Infinity), Math.atan2(NaN, 1),
]);
attempt('pow', () => [
  Math.pow(2, 10), Math.pow(-2, 3), Math.pow(2, -1), Math.pow(0, -1), Math.pow(-0, -1), Math.pow(-0, -2),
  Math.pow(1, Infinity), Math.pow(-1, -Infinity), Math.pow(0.5, Infinity), Math.pow(2, NaN), Math.pow(NaN, 0),
  Math.pow(),
]);
attempt('round', () => [
  0.5, -0.5, 1.5, 2.5, -1.5, -2.5, 0.49999999999999994, -0.49999999999999994, 4503599627370495.5, 4503599627370497,
  1e300, -0.2, -0, NaN, Infinity,
].map(Math.round));
attempt('trunc', () => [0.9, -0.9, 1e300, -1.5, -0, 2 ** 31 + 0.5, NaN, -Infinity].map(Math.trunc));
attempt('sign', () => [5, -5, 0, -0, NaN, Infinity, '-3', null].map(Math.sign));
attempt('cbrt exactas', () => [27, -8, 0, -0, 1000, 1e-300 * 0, Infinity, -Infinity, NaN, 1].map(Math.cbrt));
attempt('fround', () => [
  1.1, 1e40, -1e40, 3.4028235677973366e38, 3.4028235677973362e38, 1.401298464324817e-45, 7e-46, 7.1e-46, -0, NaN,
  16777217, 5.5,
].map(Math.fround));
attempt('f16round', () => [
  1.1, 65504, 65519.99, 65520, 5.960464477539063e-8, 2.98e-8, 2.99e-8, -0, NaN, 2049, 2051, 1e-5,
].map(Math.f16round));
attempt('clz32', () => [0, 1, -1, 0.5, 2 ** 31, 2 ** 32, 255, NaN, '8', null].map(Math.clz32));
attempt('imul', () => [
  [2, 3], [0xffffffff, 5], [2 ** 31, 2], [65536, 65536], [-5, 12], [1.9, 2.9], [NaN, 1], ['3', '4'],
].map(([a, b]) => Math.imul(a, b)));
attempt('log exactos', () => [
  Math.log2(8), Math.log2(2 ** -1074), Math.log2(2 ** 1023), Math.log10(1000), Math.log10(1e-5), Math.log(1),
  Math.log(0), Math.log(-1), Math.log1p(-1), Math.log1p(0), Math.log1p(-0), Math.log2(0), Math.log10(-0),
]);
attempt('raíces', () => [
  Math.sqrt(4), Math.sqrt(2), Math.sqrt(-0), Math.sqrt(-1), Math.sqrt(1e-320), Math.sqrt(1.7976931348623157e308),
  Math.sqrt(0.25),
]);
attempt('ceros con signo', () => [
  Math.sin(-0), Math.tan(-0), Math.asin(-0), Math.atan(-0), Math.sinh(-0), Math.tanh(-0), Math.asinh(-0),
  Math.atanh(-0), Math.expm1(-0), Math.floor(-0), Math.ceil(-0.5), Math.abs(-0),
]);
attempt('infinitos', () => [
  Math.exp(-Infinity), Math.exp(710), Math.expm1(-Infinity), Math.tanh(Infinity), Math.atanh(1), Math.acosh(0.5),
  Math.acosh(1), Math.cosh(Infinity), Math.sin(Infinity), Math.atan(Infinity), Math.acos(2), Math.asin(1.1),
]);
if (Math.sumPrecise) {
  attempt('sumPrecise', () => [
    Math.sumPrecise([]),
    Math.sumPrecise([1e308, 1e308, -1e308]),
    Math.sumPrecise([0.1, 0.2, 0.3]),
    Math.sumPrecise([1, 1e100, 1, -1e100]),
    Math.sumPrecise([-0]),
    Math.sumPrecise([-0, 0]),
    Math.sumPrecise([NaN, 1]),
    Math.sumPrecise([Infinity, -Infinity]),
    Math.sumPrecise([1e308, 1e308]),
    Math.sumPrecise(new Set([1, 2, 3])),
  ]);
  attempt('sumPrecise con texto', () => Math.sumPrecise([1, '2']));
  attempt('sumPrecise de nada', () => Math.sumPrecise());
  attempt('sumPrecise con empates', () => [
    Math.sumPrecise([1, 2 ** -53]),
    Math.sumPrecise([1, 2 ** -53, 2 ** -1074]),
    Math.sumPrecise([2 ** 53, 1, 2 ** -60]),
    Math.sumPrecise(Array(1000).fill(0.1)),
    Math.sumPrecise([2 ** 1023, 2 ** 1023, -(2 ** 1023)]),
  ]);
}
const random = Array.from({ length: 1000 }, Math.random);
console.log(
  random.every(x => x >= 0 && x < 1),
  new Set(random).size,
  Math.abs(random.reduce((a, b) => a + b) / 1000 - 0.5) < 0.06,
);
console.log(
  Object.prototype.toString.call(Math),
  Object.isFrozen(Math),
  delete Math.PI,
  Object.keys(Math).length,
  typeof Math.random(),
);
