// `Intl.NumberFormat` e `Intl.PluralRules`.
const intentar = (f) => { try { const r = f(); return typeof r === 'object' && r !== null ? JSON.stringify(r) : String(r); } catch (e) { return String(e); } };
const ver = (...fs) => fs.forEach((f) => console.log(String(f).slice(6), '→', intentar(f)));
const N = (l, o) => new Intl.NumberFormat(l, o);
const lista = [
  ['es'], ['en-US', { style: 'currency', currency: 'usd' }], ['de', { style: 'currency', currency: 'EUR', currencyDisplay: 'name', currencySign: 'accounting' }],
  ['fr', { style: 'unit', unit: 'kilometer-per-hour', unitDisplay: 'long' }], ['pt-BR', { notation: 'compact' }], ['en', { notation: 'compact', compactDisplay: 'long' }],
  ['es-CO', { style: 'percent', maximumFractionDigits: 2 }], ['it', { notation: 'scientific', maximumSignificantDigits: 3 }], ['en', { notation: 'engineering' }],
  ['en', { useGrouping: false }], ['en', { useGrouping: 'always', signDisplay: 'exceptZero' }], ['en', { useGrouping: 'min2' }], ['en', { useGrouping: '' }], ['en', { useGrouping: 'true' }],
  ['es-u-nu-arab'], ['es', { numberingSystem: 'deva' }], ['es', { numberingSystem: 'nada' }], [[], { minimumIntegerDigits: 4 }],
  ['en', { minimumFractionDigits: 2, maximumSignificantDigits: 3, roundingPriority: 'lessPrecision' }], ['en', { maximumFractionDigits: 1, roundingMode: 'floor', trailingZeroDisplay: 'stripIfInteger' }],
  ['en', { style: 'currency', currency: 'JPY' }], ['en', { minimumFractionDigits: 2, maximumFractionDigits: 2, roundingIncrement: 25 }],
];
for (const [l, o] of lista) {
  const f = N(l, o);
  console.log(JSON.stringify([l, o]), JSON.stringify(f.resolvedOptions()));
  console.log([0, -0, 1, -1234.567, 98765.4321, 1e21, NaN, Infinity, 12345678901234567890n, '0.1234567890123456789'].map(f.format).join(' | '));
  console.log(JSON.stringify(f.formatToParts(-1234567.891)));
  console.log(f.formatRange(3, 5), '|', f.formatRange(-2, 1e6), '|', f.formatRange(2, 2.0001));
}
const f = N('es');
const { format } = f;
console.log(format.name === '', format.length, format === f.format, 'prototype' in format, format(1234.5), [1000, 20000].map(format).join(' '));
ver(
  () => f.format(), () => f.format(null), () => f.format('x'), () => f.format('  12  '), () => f.format('0x10'), () => f.format('1e400'), () => f.format(Symbol()), () => f.format({ valueOf: () => 7n }), () => f.format({ toString: () => '123456789012345678901' }), () => f.format([]), () => f.format(true), () => new format(1),
  () => f.formatRange(), () => f.formatRange(1), () => f.formatRange(NaN, 1), () => f.formatRange(1, 'x'), () => f.formatRange({}, 1), () => f.formatRange(5, 1), () => f.formatRange('1', 9007199254740993n), () => f.formatRange(-Infinity, Infinity), () => f.formatRange(Symbol(), 1),
  () => f.formatRangeToParts(1, 2), () => f.formatRangeToParts(1, 1), () => f.formatRangeToParts(undefined, 1), () => N('en', { style: 'currency', currency: 'EUR' }).formatRangeToParts(1, 2),
  () => f.formatToParts(), () => f.formatToParts(NaN), () => f.formatToParts(-0), () => f.formatToParts('1.50'),
  () => Intl.NumberFormat.prototype.formatToParts.call({}, 1), () => Intl.NumberFormat.prototype.formatRange.call(f.format, 1), () => Intl.NumberFormat.prototype.formatRangeToParts.call(null),
  () => N('no_vale'), () => N('es', { style: 'currency', currency: 'EUR', minimumFractionDigits: 3 }).resolvedOptions().maximumFractionDigits,
);
const P = (l, o) => new Intl.PluralRules(l, o);
for (const [l, o] of [['es'], ['en', { type: 'ordinal' }], ['fr', { notation: 'compact' }], ['it', { type: 'ordinal', minimumFractionDigits: 1 }], ['pt', { maximumSignificantDigits: 2 }], ['de', { minimumIntegerDigits: 2, roundingMode: 'trunc' }], ['es', { notation: 'compact', compactDisplay: 'long', maximumFractionDigits: 1 }], ['es', { notation: 'scientific' }], ['es', { notation: 'compact', maximumSignificantDigits: 2 }], ['es', { roundingPriority: 'lessPrecision' }]]) {
  const p = P(l, o);
  console.log(JSON.stringify([l, o]), JSON.stringify(p.resolvedOptions()));
  console.log([0, 1, 1.5, 2, 3, 4, 8, 11, 21, 22, 1e6, 1.2e6, -1, '1', NaN, Infinity].map((n) => p.select(n)).join(), p.selectRange(0, 1), p.selectRange(1, 2), p.selectRange(1, 1));
}
const p = P('es');
ver(() => p.select(), () => p.select(1n), () => p.select('uno'), () => p.selectRange(), () => p.selectRange(1), () => p.selectRange(NaN, 1), () => p.selectRange(1, 'x'), () => p.selectRange(3, 1), () => Intl.PluralRules.prototype.select.call({}, 1), () => p.resolvedOptions().pluralCategories === p.resolvedOptions().pluralCategories);
