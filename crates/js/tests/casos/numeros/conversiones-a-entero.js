// Los números que se convierten en enteros de cada tamaño, y los operadores de bits con todo lo raro.
const values = [0, -0, 0.5, -0.5, 1.5, -1.5, 2147483647, 2147483648, -2147483648, -2147483649, 4294967295, 4294967296, 4294967297, -4294967297,
  2 ** 53, -(2 ** 53), 2 ** 53 - 1, 2 ** 63, 2 ** 84, 1e300, -1e300, 5e-324, NaN, Infinity, -Infinity, '12', ' 12 ', '0x1F', '-0x1F', '1e3', '', 'x', null, undefined, true, [], [5], [1, 2], {}];
for (const v of values) console.log(
  typeof v,
  Object.is(v, -0) ? '-0' : String(v),
  '|',
  v | 0,
  v >>> 0,
  ~v,
  v << 1,
  v >> 1,
  v >>> 1,
  v & 0xff,
  v ^ 1,
  Math.clz32(v),
  Math.imul(v, 3),
);
console.log(
  1 << 31, 1 << 32, 1 << 33, 1 << -1, -1 >> 31, -1 >>> 31, -1 >>> 32, -1 >>> 0, 1 << 31 >>> 31, 5 >> 1.9, 2 ** 32 >> 0,
  2 ** 31 >> 31,
);
console.log(
  (2 ** 31 - 1) + 1, -(2 ** 31) - 1, (2 ** 31 - 1) * 2, -2147483648 * -1, 65536 * 65536, 46341 * 46341, -46341 * 46341,
  2147483647 + 2147483647,
);
console.log(
  Object.is(0 * -1, -0), Object.is(-5 % 5, -0), Object.is(0 / -3, -0), Object.is(-0 + 0, 0), Object.is(-0 - 0, -0),
  Object.is(-0 + -0, -0), Object.is(-(0), -0),
);
let i = 2147483646;
i++; console.log(i); i++; console.log(i); i++; console.log(i);
let j = -2147483647;
j--; console.log(j); j--; console.log(j);
console.log(
  -(-2147483648), 7 / 2, 8 / 2, 1 / 3 * 3, 6 / 3 | 0, 7 % -3, -7 % 3, 5.5 % 2, -2147483648 % -1, 2 ** 31 % 2 ** 16,
  1 % 0, 0 % 5, Infinity % 5, 5 % Infinity,
);
let sum = 0;
for (let k = 0; k < 100000; k++) sum += k * k;
console.log(sum);
let product = 1;
for (let k = 1; k < 25; k++) product *= k;
console.log(product);
let counter = 4294967290;
for (let k = 0; k < 10; k++) counter++;
console.log(counter, counter | 0, counter >>> 0);
console.log(
  2 ** 0.5, (-8) ** (1 / 3), (-2) ** 3, 2 ** -1074, 2 ** -1075, NaN ** 0, 1 ** Infinity, (-1) ** 0.5, 0 ** 0,
  (-0) ** -1, (-0) ** -2, 10 ** 308 * 10, 10 ** -5,
);
for (const v of values) console.log(
  String(v), Number(v), +v, -v, Number.isInteger(v), Number.isSafeInteger(v), Math.max(v), Math.abs(v),
);
