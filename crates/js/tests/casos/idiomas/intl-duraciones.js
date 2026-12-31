// `Intl.DurationFormat`.
const intentar = (f) => { try { const r = f(); return typeof r === 'object' && r !== null ? JSON.stringify(r) : JSON.stringify(r); } catch (e) { return String(e); } };
const ver = (...fs) => fs.forEach((f) => console.log(String(f).slice(6), '→', intentar(f)));
const D = (l, o) => new Intl.DurationFormat(l, o);
const larga = { years: 1, months: 2, weeks: 3, days: 4, hours: 5, minutes: 6, seconds: 7, milliseconds: 8, microseconds: 9, nanoseconds: 10 };
const duraciones = [larga, { hours: 1, minutes: 5 }, { hours: 0, minutes: 0, seconds: 3 }, { hours: 1, seconds: 3 }, { minutes: 90, seconds: 1, milliseconds: 1500 }, { seconds: 0 }, { days: -1, hours: -2, minutes: -3 }, { hours: 0, minutes: -5 }, { hours: 12345, milliseconds: 5 }, { milliseconds: 1234567, nanoseconds: 1 }, { years: 1000 }, 'P1Y2M3DT4H5M6.7S', '-PT0.5S'];
for (const l of ['es', 'en', 'fr', 'de', 'pt', 'it']) for (const style of ['long', 'short', 'narrow', 'digital']) {
  const f = D(l, { style });
  console.log(l, style, duraciones.map((d) => f.format(d)).join(' | '));
}
for (const [l, o] of [
  ['es'], ['es', { style: 'digital' }], ['en', { hours: 'numeric' }], ['en', { hours: '2-digit', fractionalDigits: 2 }], ['en', { minutes: 'numeric' }], ['en', { seconds: 'numeric' }], ['en', { milliseconds: 'numeric' }], ['en', { microseconds: 'numeric', fractionalDigits: 1 }], ['en', { nanoseconds: 'numeric' }], ['en', { minutes: 'numeric', minutesDisplay: 'auto' }], ['en', { hours: 'numeric', hoursDisplay: 'auto', minutesDisplay: 'auto', secondsDisplay: 'auto' }],
  ['en', { style: 'digital', hoursDisplay: 'auto' }], ['en', { style: 'digital', minutesDisplay: 'auto', secondsDisplay: 'auto' }], ['en', { style: 'digital', fractionalDigits: 3 }], ['en', { style: 'digital', days: 'long', daysDisplay: 'always' }], ['es', { yearsDisplay: 'always', style: 'long' }], ['es-u-nu-arab', { style: 'digital' }], ['es', { numberingSystem: 'thai', seconds: '2-digit' }], ['es', { style: 'long', hours: 'narrow', minutes: 'short', fractionalDigits: 0 }],
  ['en', { style: 'narrow', seconds: 'long', milliseconds: 'numeric', fractionalDigits: 0 }],
]) {
  const f = D(l, o);
  console.log(JSON.stringify([l, o]), JSON.stringify(f.resolvedOptions()));
  console.log(duraciones.map((d) => f.format(d)).join(' | '));
  console.log(JSON.stringify(f.formatToParts(larga)));
  console.log(JSON.stringify([f.formatToParts(duraciones[6]), f.formatToParts(duraciones[3])]));
}
const f = D('es');
const leidas = [];
f.format(new Proxy({ days: 1 }, { get: (o, c) => { leidas.push(String(c)); return o[c]; } }));
console.log(leidas.join());
ver(
  () => f.format(), () => f.format(5), () => f.format(null), () => f.format({}), () => f.format([]), () => f.format({ day: 1 }), () => f.format({ days: undefined }), () => f.format({ days: 1.5 }), () => f.format({ days: NaN }), () => f.format({ days: Infinity }), () => f.format({ days: 'x' }), () => f.format({ days: '3' }), () => f.format({ days: 1n }), () => f.format({ days: Symbol() }), () => f.format({ days: null }), () => f.format({ days: 1, hours: -1 }), () => f.format({ days: -0 }), () => D('es', { daysDisplay: 'always' }).format({ days: -0 }),
  () => f.format({ years: 4294967295 }), () => f.format({ years: 4294967296 }), () => f.format({ seconds: 9007199254740991 }), () => f.format({ seconds: 9007199254740992 }), () => f.format({ days: 104249991375 }), () => f.format({ nanoseconds: 1e300 }), () => f.format({ milliseconds: 9007199254740991000, seconds: 0 }), () => f.format({ hours: 1, days: 0.5, minutes: NaN }), () => f.format({ weeks: 9.3e18 }), () => f.format({ weeks: 9.2e18 }), () => f.format({ microseconds: 1e300 }), () => f.format({ microseconds: 1e300, years: 1e30 }), () => f.format({ microseconds: 1e300, minutes: NaN }),
  () => f.format(''), () => f.format('hola'), () => f.format('P'), () => f.format('PT'), () => f.format('P1D'), () => f.format('p1dt2h'), () => f.format('P1DT'), () => f.format('+P1W'), () => f.format('P1.5D'), () => f.format('PT1.5H'), () => f.format('PT1,25M'), () => f.format('PT1.5H3M'), () => f.format('P1M1Y'), () => f.format('PT1.1234567891S'), () => f.format('P99999999999Y'), () => f.format('PT0.000000001H'), () => f.format(' P1D'),
  () => f.format('-'), () => f.format('P1'), () => f.format('P1DX'), () => f.format('P 1D'), () => f.format('PT1.H'), () => f.format('PT.5H'), () => f.format('PT1M1H'), () => f.format('PT1.1234567891'), () => f.format('P1H'), () => f.format('PT1D'), () => f.format('P1DTT1H'), () => f.format('PT1.5S '), () => f.format('é'), () => f.format('PT18446744073709551616S'), () => f.format('PT9007199254740992S'), () => f.format('PT0.123456789H'), () => f.format('-P1Y2M3W4DT5H6M7,8S'),
  () => f.format.call({}), () => D('es', { hours: 'x' }), () => D('es', { hoursDisplay: 'x' }), () => D('es', { fractionalDigits: -1 }), () => D('es', { fractionalDigits: 1.9 }).resolvedOptions().fractionalDigits, () => D('es', { fractionalDigits: 'x' }), () => D('es', { fractionalDigits: 9.5 }),
);
