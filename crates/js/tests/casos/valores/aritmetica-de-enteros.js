// Los enteros pequeños tienen un camino propio: aquí se le lleva a sus límites.
const max = 2147483647, min = -2147483648;
console.log(
  max + 1, min - 1, max * max, min * min, max * min, -min, max + max, min + min, min * -1, min / -1, min % -1,
);
console.log(
  1 / 0, -1 / 0, 0 / 0, 1 / -0, -0 + 0, -0 + -0, 0 - 0, -0 - 0, 0 * -1, -5 % 5, 5 % -5, -0 % 5, 5 % 0, 5 % Infinity,
  Infinity % 5,
);
const show = x => Object.is(x, -0) ? '-0' : String(x);
console.log([0 * -1, -5 % 5, -0 % 5, -0 - 0, -0 + 0, 0 / -3, -4 % 2, Math.round(-0.4), -(0), 0 * -0].map(show).join());
let n = max; n++; console.log(n); n--; console.log(n);
let m = min; m--; console.log(m); m++; console.log(m);
let z = 0; z = -z; console.log(show(z), show(-z), show(z * 1), show(z + 0));
let i = 0; for (let k = 0; k < 100; k++) i += max; console.log(i);
let p = 1; for (let k = 0; k < 60; k++) p *= 3; console.log(p);
let q = 1000000; for (let k = 0; k < 5; k++) q /= 7; console.log(q);
console.log(7 / 2, 6 / 2, -7 / 2, 1 / 3, 9 / 3, 0 / 5, show(0 / -5), show(-0 / 5));
console.log(5 % 3, -5 % 3, 5 % -3, 5.5 % 2, -5.5 % 2, 1e20 % 3, 0.3 % 0.1, 2 ** 53 % 10);
console.log(
  2 ** 10, 2 ** -1, (-2) ** 3, 2 ** 0.5, 0 ** 0, NaN ** 0, 1 ** Infinity, (-8) ** (1 / 3), 2 ** 3 ** 2, 10 ** 308 * 10,
);
console.log(
  +true, +null, +undefined, +'', +' 12 ', +'1e3', +'0b101', +'0o17', +'0xfF', +'-0x1', +'1_000', +'.5', +'5.', +'.',
  +'+5', +'++5', +'Infinity', +'-Infinity', +'infinity',
);
var big = 4294967296;
console.log(big | 0, (big + 5) | 0, (big * big + 1) | 0, ~~-1.9, ~~NaN, ~~Infinity, 1e10 | 0, -1e10 | 0);
