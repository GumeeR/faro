// Cuentas con miles de cifras: factoriales, potencias, raíces, Fibonacci y máximo común divisor.
const digest = n => {
  const text = n.toString();
  return [text.length, text.slice(0, 12), text.slice(-12), [...text].reduce((s, d) => s + +d, 0)].join(' ');
};
let factorial = 1n;
for (let i = 1n; i <= 1000n; i++) factorial *= i;
console.log('1000!', digest(factorial));
let back = factorial;
for (let i = 1000n; i > 1n; i--) { if (back % i !== 0n) console.log('no divide', i); back /= i; }
console.log(back);
console.log('3^5000', digest(3n ** 5000n), 3n ** 5000n % 1000007n);
const sqrt = n => {
  let x = 1n << BigInt(n.toString(2).length + 1 >> 1);
  for (;;) { const y = (x + n / x) >> 1n; if (y >= x) return x; x = y; }
};
const two = sqrt(2n * 10n ** 2000n);
console.log('raíz de 2', digest(two), two * two <= 2n * 10n ** 2000n, (two + 1n) ** 2n > 2n * 10n ** 2000n);
const fib = n => {
  let [a, b] = [0n, 1n];
  for (const bit of n.toString(2)) { [a, b] = [a * (2n * b - a), a * a + b * b]; if (bit === '1') [a, b] = [b, a + b]; }
  return a;
};
console.log('fib(10000)', digest(fib(10000)), fib(90), fib(300) % 1000000007n);
const gcd = (a, b) => { while (b) [a, b] = [b, a % b]; return a; };
console.log(gcd(fib(3000), fib(1800)) === fib(600), gcd(factorial, 3n ** 600n) === 3n ** 498n);
const modpow = (b, e, m) => {
  let r = 1n;
  for (b %= m; e > 0n; e >>= 1n) { if (e & 1n) r = r * b % m; b = b * b % m; }
  return r;
};
const mersenne = 2n ** 521n - 1n;
console.log(modpow(3n, mersenne - 1n, mersenne), modpow(7n, 2n ** 300n, 10n ** 50n));
// Pi con la fórmula de Machin.
const arctan = (x, unity) => {
  let sum = 0n, term = unity / x, n = 1n, sign = 1n;
  while (term) { sum += sign * (term / n); term /= x * x; n += 2n; sign = -sign; }
  return sum;
};
const unity = 10n ** 1010n;
const pi = 4n * (4n * arctan(5n, unity) - arctan(239n, unity)) / 10n ** 10n;
console.log('pi', digest(pi), String(pi).slice(990, 1001));
// En otras bases, de ida y de vuelta.
for (const radix of [2, 3, 7, 8, 16, 32, 36]) {
  const text = factorial.toString(radix);
  let value = 0n;
  for (const digit of text) value = value * BigInt(radix) + BigInt(parseInt(digit, radix));
  console.log(radix, text.length, text.slice(0, 20), value === factorial, (-factorial).toString(radix)[0]);
}
console.log(
  BigInt('0x' + factorial.toString(16)) === factorial,
  BigInt('0b' + factorial.toString(2)) === factorial,
  BigInt('0o' + factorial.toString(8)) === factorial,
  BigInt(factorial.toString()) === factorial,
);
console.log(
  Number(factorial),
  Number(-(2n ** 1023n)),
  Number(2n ** 1024n),
  Number(2n ** 53n + 1n),
  Number(2n ** 53n + 3n),
  Number(9007199254740993n * 2n ** 100n),
  Number(2n ** 1024n - 2n ** 970n),
  Number(2n ** 1024n - 2n ** 970n - 1n),
);
let random = 12345n, bad = 0;
const next = bits => {
  let r = 0n;
  for (let i = 0; i < bits; i += 31) {
    random = (random * 1103515245n + 12345n) % 2147483648n;
    r = (r << 31n) | random;
  }
  return r;
};
for (let i = 0; i < 300; i++) {
  const a = next(10 + i * 7) - next(5 + i * 7), b = next(8 + i * 3) + 1n;
  const q = a / b, r = a % b;
  if (q * b + r !== a || (r < 0n ? -r : r) >= b || (r !== 0n && r < 0n !== a < 0n)) bad++;
}
console.log('divisiones mal', bad);
