console.log(
  0n, -0n, 123n, 0xffn, 0b11n, 0o17n, 1_000n, -5n, 10n ** 30n, (-3n) ** 3n, 7n / 2n, -7n / 2n, 7n % 2n, -7n % 2n,
  7n % -2n, 2n ** 0n,
);
let f = 1n;
for (let i = 1n; i <= 60n; i++) f *= i;
console.log(f);
let g = f;
for (let i = 60n; i > 0n; i--) g /= i;
console.log(g);
console.log(f / 10n ** 40n, f % 10n ** 40n, -f / 7n ** 20n, -f % 7n ** 20n);
let a = 1n, b = 1n;
for (let i = 0; i < 500; i++) [a, b] = [b, a + b];
console.log(a);
console.log((2n ** 521n - 1n) % (2n ** 127n - 1n), 3n ** 200n / 2n ** 300n);
for (const v of [
  1, 1.5, NaN, Infinity, 2 ** 70, '12', ' 12 ', '0xff', '-0xff', '1.5', '', 'a', true, null, undefined, Symbol('s'),
  [5], {}, 1e21,
]) try { console.log(BigInt(v)); } catch (e) { console.log(e.name, e.message); }
for (const [bits, n] of [
  [8, 255n], [8, 256n], [8, -1n], [8, 128n], [64, 2n ** 63n], [64, -(2n ** 63n) - 1n], [0, 5n], [1, 1n],
  [65, 2n ** 64n], [200, -1n], [3, 25n],
]) console.log(bits, n, BigInt.asIntN(bits, n), BigInt.asUintN(bits, n));
for (const x of [
  () => BigInt.asIntN(-1, 1n),
  () => BigInt.asIntN(2 ** 53, 1n),
  () => BigInt.asUintN(8, 1),
  () => new BigInt(1),
  () => 1n + 1,
  () => 1n / 0n,
  () => 1n % 0n,
  () => 2n ** -1n,
  () => +1n,
  () => Math.max(1n),
  () => BigInt.prototype.toString.call(1),
  () => (1n).toString(1),
  () => 1n * '2',
]) try { console.log(x()); } catch (e) { console.log(e.name, e.message); }
console.log(
  typeof 1n,
  typeof Object(1n),
  Object(1n),
  1n == 1,
  1n === 1,
  2n > 1,
  [3n, 1, 2n, 10n, 4].sort((a, b) => (a < b ? -1 : a > b ? 1 : 0)),
  0n ? 't' : 'f',
  !1n,
  1n && 2n,
  (123n).toString(),
  (255n).toString(16),
  (12n).toLocaleString('en'),
  BigInt('0b101'),
  BigInt('9'.repeat(40)),
  Number(2n ** 1024n),
  Number(-(2n ** 60n) - 1n),
  parseInt('12n'),
  BigInt.asUintN(64, -5n).toString(16),
);
let c = 5n;
c += 2n;
c -= 1n;
c *= 10n;
c /= 7n;
c %= 5n;
c **= 3n;
c <<= 3n;
c >>= 1n;
c |= 1n;
c ^= 7n;
c &= 255n;
console.log(c, c++, ++c, -c, - -c);
