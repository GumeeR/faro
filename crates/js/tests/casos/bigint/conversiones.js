// De BigInt a otros tipos y al revés.
const t = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', `${e.name}: ${e.message}`); }
};
t('BigInt(texto)', () => [
  BigInt('0'), BigInt('-0'), BigInt('  12  '), BigInt(''), BigInt('0xff'), BigInt('0b101'), BigInt('0o17'),
  BigInt('+5'), BigInt('00012'),
].join());
for (const bad of [
  '1.5', '1n', 'abc', '-0x1', '0x', '1e3', '1_000', '--1', '1 2', '\u00b2', '0b2', '- 1', '+', 'Infinity', 'NaN',
])
  t(`BigInt(${JSON.stringify(bad)})`, () => BigInt(bad));
t('BigInt(número)', () => [BigInt(5), BigInt(-0), BigInt(2 ** 53), BigInt(1e21), BigInt(Number.MAX_VALUE)].join());
for (const bad of [
  1.5, NaN, Infinity, -Infinity, undefined, null, Symbol('s'),
]) t(`BigInt(${String(bad)})`, () => BigInt(bad));
t('BigInt(otros)', () => [
  BigInt(true),
  BigInt(false),
  BigInt([]),
  BigInt([7]),
  BigInt({ valueOf: () => 3 }),
  BigInt({ [Symbol.toPrimitive]: () => '9' }),
  BigInt(5n),
].join());
t('BigInt()', () => BigInt());
t('new BigInt', () => new BigInt(1));
t('Number(b)', () => [
  Number(5n), Number(-(2n ** 64n)), Number(2n ** 1024n), Number(2n ** 53n + 1n), Number(2n ** 53n + 2n),
  Number(2n ** 53n + 3n), Number(0n),
].join());
t('+b', () => +1n);
t('b | 0', () => 1n | 0);
t('parseInt', () => [parseInt('12n'), parseInt(12n), parseFloat(12n)].join());
t('isNaN', () => isNaN(1n));
t('isInteger', () => Number.isInteger(1n));
t('Math.max', () => Math.max(1n));
t('texto', () => [
  `${10n}`, 10n + '', String(-5n), 255n.toString(16), (-255n).toString(2), 35n.toString(36), 0n.toString(2),
].join());
for (const bad of [1, 37, 0, NaN, 'x']) t(`toString(${bad})`, () => 1n.toString(bad));
t('toLocaleString', () => typeof 1n.toLocaleString());
t('booleano', () => [!!0n, !!1n, 0n || 'cero', 1n && 'uno', !0n].join());
t('typeof', () => [typeof 1n, typeof Object(1n)].join());
t('Object(1n)', () => [Object(1n) + 1n, Object(1n) == 1n, Object(1n) === 1n, Object(1n).valueOf() === 1n].join());
t('valueOf ajeno', () => BigInt.prototype.valueOf.call(1));
t('toString ajeno', () => BigInt.prototype.toString.call('1'));
t('toStringTag', () => Object.prototype.toString.call(1n) + BigInt.prototype[Symbol.toStringTag]);
t('JSON', () => JSON.stringify({ a: 1n }));
t('JSON con toJSON', () => {
  BigInt.prototype.toJSON = function () { return this + 'n'; };
  const r = JSON.stringify({ a: 1n });
  delete BigInt.prototype.toJSON;
  return r;
});
t('como clave', () => { const o = { [1n]: 'a', 2n: 'b' }; return [o[1], o[2n], Object.keys(o)].join(); });
t('índice de array', () => [10, 20, 30][1n]);
t('literales', () => [0xffn, 0b11n, 0o7n, 1_000n, 0n].join());
t('length y name', () => [BigInt.length, BigInt.name].join());
const big = 123456789012345678901234567890123456789012345678901234567890n;
for (const radix of [2, 3, 7, 8, 10, 16, 31, 32, 36]) console.log(radix, big.toString(radix));
console.log(big, [big], { big }, Object(big));
