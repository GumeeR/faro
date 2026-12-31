// Identidades que las funciones de Math tienen que cumplir en miles de puntos, con el margen de los últimos bits.
let seed = 12345;
const random = () => (seed = (Math.imul(seed, 1103515245) + 12345) >>> 0) / 2 ** 32;
const between = (low, high) => low + random() * (high - low);
const check = (name, low, high, f, g, margin = 1e-14) => {
  let bad = 0, example;
  for (let i = 0; i < 2000; i++) {
    const x = between(low, high), a = f(x), b = g(x);
    if (!(Math.abs(a - b) <= margin * Math.max(1, Math.abs(a), Math.abs(b)))) { bad++; example ??= [x, a, b]; }
  }
  console.log(name, bad, example ?? '');
};
const {
  sin, cos, tan, asin, acos, atan, atan2, exp, expm1, log, log1p, log2, log10, sinh, cosh, tanh, asinh, acosh, atanh,
  cbrt, sqrt, hypot, PI, pow,
} = Math;
check('sin² + cos²', -1e6, 1e6, x => sin(x) ** 2 + cos(x) ** 2, () => 1);
check('sin(2x)', -1e3, 1e3, x => sin(2 * x), x => 2 * sin(x) * cos(x));
check('tan', -1.5, 1.5, tan, x => sin(x) / cos(x), 1e-13);
check('asin(sin)', -1.5, 1.5, x => asin(sin(x)), x => x, 1e-13);
check('acos(cos)', 0.05, 3.1, x => acos(cos(x)), x => x, 1e-13);
check('atan(tan)', -1.5, 1.5, x => atan(tan(x)), x => x);
check('atan2', -PI, PI, x => atan2(sin(x), cos(x)), x => x);
check('exp(log)', 1e-300, 1e300, x => exp(log(x)) / x, () => 1, 1e-12);
check('log(exp)', -700, 700, x => log(exp(x)), x => x);
check('expm1', -5, 5, expm1, x => exp(x) - 1);
check('log1p', -0.9, 10, log1p, x => log(1 + x));
check('log1p(expm1)', -1e-5, 1e-5, x => log1p(expm1(x)) / x, () => 1);
check('log2', 1e-9, 1e9, log2, x => log(x) / Math.LN2);
check('log10', 1e-9, 1e9, log10, x => log(x) / Math.LN10);
check('sinh', -20, 20, sinh, x => (exp(x) - exp(-x)) / 2);
check('cosh² - sinh²', -3, 3, x => cosh(x) ** 2 - sinh(x) ** 2, () => 1, 1e-12);
check('tanh', -20, 20, tanh, x => sinh(x) / cosh(x));
check('asinh(sinh)', -20, 20, x => asinh(sinh(x)), x => x);
check('acosh(cosh)', 0.1, 20, x => acosh(cosh(x)), x => x, 1e-13);
check('atanh(tanh)', -3, 3, x => atanh(tanh(x)), x => x, 1e-13);
check('cbrt', -1e9, 1e9, x => cbrt(x) ** 3 / x, () => 1);
check('sqrt', 0, 1e9, x => sqrt(x) * sqrt(x) / x, () => 1);
check('hypot', 0, 1e9, x => hypot(3 * x, 4 * x), x => 5 * x);
check('pow', 0.01, 100, x => pow(x, 2.5), x => x * x * sqrt(x));
check('pow entero', -10, 10, x => pow(x, 3), x => x * x * x);
// Las potencias que se pueden escribir exactas lo son.
console.log(Array.from({ length: 53 }, (_, i) => 2 ** i).every(
  (x, i) => log2(x) === i,
), Array.from({ length: 23 }, (_, i) => 10 ** i).join(), [
  3 ** 33, 7 ** 18, 5 ** 22, 15 ** 13,
].join());
console.log(
  Array.from({ length: 200 }, (_, i) => cbrt(i ** 3)).every((x, i) => x === i),
  Array.from({ length: 200 }, (_, i) => sqrt(i * i)).every((x, i) => x === i),
);
console.log([
  1e22, 1e15, 2 ** 100, 1e300, 123456789012,
].map(x => [sin(x), cos(x), tan(x)].map(y => y.toPrecision(12)).join(' ')).join(' '));
