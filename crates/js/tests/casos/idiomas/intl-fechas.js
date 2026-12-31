// `Intl.DateTimeFormat` e `Intl.RelativeTimeFormat`.
const intentar = (f) => { try { const r = f(); return typeof r === 'object' && r !== null ? JSON.stringify(r) : String(r); } catch (e) { return String(e); } };
const ver = (...fs) => fs.forEach((f) => console.log(String(f).slice(6), '→', intentar(f)));
const D = (l, o) => new Intl.DateTimeFormat(l, o);
const dia = Date.UTC(2024, 1, 29, 17, 5, 9, 87), otro = Date.UTC(2024, 2, 3, 1, 30);
for (const [l, o] of [
  ['es'], ['en-US', { dateStyle: 'full', timeStyle: 'long' }], ['de', { dateStyle: 'medium' }], ['fr', { timeStyle: 'short', timeZone: 'Europe/Paris' }],
  ['es-CO', { weekday: 'long', year: 'numeric', month: 'long', day: 'numeric' }], ['en', { hour: 'numeric', minute: '2-digit', hourCycle: 'h23' }], ['en-GB', { hour: 'numeric', hour12: true, dayPeriod: 'short' }],
  ['pt-BR', { month: 'short', day: '2-digit', timeZone: 'utc' }], ['it', { era: 'short', year: '2-digit' }], ['en', { second: 'numeric', fractionalSecondDigits: 3 }],
  ['en', { timeZone: 'America/New_York', timeZoneName: 'short' }], ['es-u-hc-h12-nu-arab', { hour: '2-digit' }], ['en', { timeZone: '+05:30', timeStyle: 'full' }], ['es', { hour12: false, hour: 'numeric' }], ['en-u-ca-gregory', { month: 'narrow' }],
]) {
  const f = D(l, o);
  console.log(JSON.stringify([l, o]), JSON.stringify(f.resolvedOptions()));
  console.log(f.format(dia), '|', JSON.stringify(f.formatToParts(dia)));
  console.log(f.formatRange(dia, otro), '|', f.formatRange(dia, dia), '|', JSON.stringify(f.formatRangeToParts(dia, dia + 36e5)));
}
const f = D('es', { timeZone: 'UTC' });
const { format } = f;
console.log(format.name === '', format.length, format === f.format, 'prototype' in format, format(0), [0, 864e5].map(format).join(' '));
ver(
  () => f.format(new Date(dia)), () => f.format(NaN), () => f.format('x'), () => f.format(null), () => f.format(1n), () => f.format(8.64e15), () => f.format(8.64e15 + 1), () => f.format(-1e14), () => f.format('5'), () => f.format(true),
  () => f.format() === f.format(Date.now()), () => f.formatToParts().length, () => f.formatToParts(NaN), () => f.formatRange(), () => f.formatRange(1), () => f.formatRange(1, NaN), () => f.formatRange(864e6, 0), () => f.formatRangeToParts(undefined, 1),
  () => Intl.DateTimeFormat.prototype.formatRange.call({}), () => Intl.DateTimeFormat.prototype.formatToParts.call(5), () => D('es', { timeZone: '' }), () => D('es', { timeZone: 'europe/madrid' }).resolvedOptions().timeZone, () => D('es', { timeZone: '-0300' }).resolvedOptions().timeZone,
  () => D().resolvedOptions().timeZone, () => D().resolvedOptions().locale, () => D('es', { hour12: true, hourCycle: 'h23', hour: 'numeric' }).resolvedOptions().hourCycle,
);
const R = (l, o) => new Intl.RelativeTimeFormat(l, o);
const unidades = ['second', 'minutes', 'hour', 'days', 'week', 'months', 'quarter', 'years'];
for (const [l, o] of [['es'], ['en', { numeric: 'auto' }], ['fr', { style: 'short' }], ['de', { style: 'narrow', numeric: 'auto' }], ['pt', { numeric: 'auto', style: 'long' }], ['it', { numberingSystem: 'thai' }]]) {
  const r = R(l, o);
  console.log(JSON.stringify([l, o]), JSON.stringify(r.resolvedOptions()));
  for (const u of unidades) console.log([-2, -1, -0, 0, 1, 1.5, 12345].map((n) => r.format(n, u)).join(' | '));
  console.log(JSON.stringify([r.formatToParts(-1, 'day'), r.formatToParts(1234.5, 'years'), r.formatToParts(2, 'hour')]));
}
const r = R('es');
ver(() => r.format(), () => r.format(1), () => r.format(1, 'siglo'), () => r.format(NaN, 'day'), () => r.format(NaN, 'siglo'), () => r.format(1n, 'day'), () => r.format('3', 'day'), () => r.format(1, Symbol()), () => r.formatToParts(Infinity, 'day'), () => r.formatToParts(1, 'siglo'), () => r.format.call({}, 1, 'day'), () => r.format(1, 'DAY'));
