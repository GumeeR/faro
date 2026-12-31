// `<`, `>`, `<=` y `>=`: las cadenas se comparan por unidades y lo demás como números.
const values = [
  0, -0, 1, -1, NaN, Infinity, '', '1', '10', '9', 'a', 'B', '\uffff', '\u{10000}', true, null, undefined, 1n, -1n,
  10n, [2], {}, '1.5', '1x',
];
for (const a of values) console.log(values.map(b => [a < b, a > b, a <= b, a >= b].map(x => +x).join('')).join(' '));
const log = [];
const t = (n, v) => ({ valueOf() { log.push(n); return v; } });
console.log(t('a', 1) < t('b', 2), t('c', 1) > t('d', 2), t('e', 1) <= t('f', 1), t('g', 1) >= t('h', 2), log.join());
console.log(
  2n ** 100n > 1e30,
  2n ** 100n < 1.2676506002282295e30,
  1n < 1.5,
  2n > 1.5,
  9007199254740993n > 9007199254740992,
  1n < Infinity,
  1n > -Infinity,
  1n < NaN,
);
console.log('1' < 2n, 'x' < 2n, '0x10' > 15n, 1n < '1.5');
try { Symbol() < 1; } catch (e) { console.log(e.message); }
try { ({ valueOf: 1, toString: 1 }) < 1; } catch (e) { console.log(e.message); }
