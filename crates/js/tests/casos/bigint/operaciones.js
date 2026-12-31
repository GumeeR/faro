// Aritmética de BigInt: signos, ceros, desplazamientos y tipos mezclados.
const t = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', `${e.name}: ${e.message}`); }
};
const values = [
  0n, 1n, -1n, 2n, -2n, 7n, -7n, 255n, 2n ** 31n, 2n ** 32n - 1n, 2n ** 63n, -(2n ** 63n), 2n ** 64n, 2n ** 64n - 1n,
  -(2n ** 64n), 10n ** 30n, -(10n ** 30n),
];
const ops = {
  '+': (a, b) => a + b, '-': (a, b) => a - b, '*': (a, b) => a * b, '/': (a, b) => a / b, '%': (a, b) => a % b,
  '&': (a, b) => a & b, '|': (a, b) => a | b, '^': (a, b) => a ^ b, '<': (a, b) => a < b, '==': (a, b) => a == b,
};
for (const [name, op] of Object.entries(ops)) {
  let line = '';
  for (const a of values) for (const b of values) {
    try { line += op(a, b) + ' '; } catch (e) { line += e.message + ' '; }
  }
  let hash = 0;
  for (const c of line) hash = (hash * 31 + c.charCodeAt()) | 0;
  console.log(name, hash, line.slice(0, 160));
}
for (const a of values) console.log(a, -a, ~a, a << 1n, a >> 1n, a << 65n, a >> 65n, a << -3n, a >> -3n, a ** 3n);
t('** negativo', () => 2n ** -1n);
t('0n ** 0n', () => 0n ** 0n);
t('1n ** enorme', () => [1n ** (10n ** 30n), (-1n) ** (10n ** 30n + 1n), 0n ** (10n ** 30n)].join());
t('2n ** enorme', () => 2n ** (2n ** 40n));
t('desplazar enorme', () => 1n << (2n ** 40n));
t('desplazar a la derecha enorme', () => [1n >> (2n ** 70n), -1n >> (2n ** 70n), 0n << (2n ** 70n)].join());
t('/ 0n', () => 1n / 0n);
t('% 0n', () => 1n % 0n);
t('>>>', () => 1n >>> 0n);
for (const [name, op] of Object.entries(ops).slice(0, 8)) t('mezclar ' + name, () => op(1n, 1));
t('sumar texto', () => 1n + 'a' + (2n + ''));
t('++', () => { let x = 1n; const old = x++; ++x; x--; return [old, x, typeof x].join(); });
t('asignaciones', () => {
  let x = 5n;
  x += 2n;
  x *= 3n;
  x -= 1n;
  x /= 3n;
  x %= 4n;
  x **= 3n;
  x <<= 2n;
  x |= 1n;
  x &= 0xfn;
  x ^= 2n;
  x >>= 1n;
  return x;
});
t('+= con número', () => { let x = 1n; x += 1; return x; });
t('comparar con números', () => [
  1n < 1.5, 2n > 1.5, 1n == 1, 1n === 1, 1n == '1', 1n == true, 1n < 'x', 1n == NaN, 2n ** 64n > 1e18,
  10n ** 400n < Infinity, 1n < '2', 0n == '', 1n == '1n',
].join());
t('ordenar', () => [3n, 1, 2n, 10n, 5].sort((a, b) => (a < b ? -1 : a > b ? 1 : 0)).join());
t('ordenar por texto', () => [3n, 1n, 10n].sort().join());
t('Object.is', () => [
  Object.is(1n, 1n), Object.is(0n, -0n), [1n].includes(1n), [1n].indexOf(1n), new Set([1n, 1n, 1]).size,
].join());
t('asIntN', () => [
  [8, 127n], [8, 128n], [8, 255n], [8, -129n], [0, 5n], [1, 1n], [64, 2n ** 63n], [65, 2n ** 64n], [200, -5n],
  [3, 25n],
].map(a => BigInt.asIntN(...a)).join());
t('asUintN', () => [
  [8, 255n], [8, 256n], [8, -1n], [0, 5n], [1, 3n], [64, -1n], [64, 2n ** 64n], [65, -1n], [200, 5n],
].map(a => BigInt.asUintN(...a)).join());
t('asUintN de un negativo enorme', () => BigInt.asUintN(2 ** 53 - 1, -1n));
t('asUintN mal', () => BigInt.asUintN(-1, 1n));
t('asIntN con número', () => BigInt.asIntN(8, 1));
t('factorial', () => { let f = 1n; for (let i = 1n; i <= 60n; i++) f *= i; return f; });
t('fibonacci', () => { let a = 0n, b = 1n; for (let i = 0; i < 500; i++) [a, b] = [b, a + b]; return a; });
t('mcd', () => {
  const g = (a, b) => (b ? g(b, a % b) : a);
  return g(2n ** 100n * 3n ** 20n, 6n ** 50n) === 2n ** 50n * 3n ** 20n;
});
t('raíz', () => {
  const n = 10n ** 60n;
  let x = n;
  for (; ;) { const y = (x + n / x) >> 1n; if (y >= x) return x; x = y; }
});
t('módulo', () => {
  const pow = (b, e, m) => { let r = 1n; for (; e; e >>= 1n) { if (e & 1n) r = r * b % m; b = b * b % m; } return r; };
  return pow(3n, 2n ** 127n - 2n, 2n ** 127n - 1n);
});
