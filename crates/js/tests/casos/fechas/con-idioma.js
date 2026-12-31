// `toLocaleString` y los otros dos con idiomas y opciones. En qué orden se leen, y cómo se quejan.
const d = new Date(Date.UTC(2024, 0, 5, 18, 7, 9, 45));
const probar = (f) => { try { console.log(String(f).slice(6), '→', f()); } catch (e) { console.log(String(f).slice(6), '→', String(e)); } };
const metodos = ['toLocaleString', 'toLocaleDateString', 'toLocaleTimeString'];
for (const m of metodos) for (const idioma of [undefined, 'es', 'es-ES', 'es-MX', 'en', 'en-GB', 'fr', 'de', 'pt-BR', 'zz', [], ['zz', 'fr'], { length: 1, 0: 'en' }, 5, true, new Set(['en'])]) console.log(m, idioma, d[m](idioma));
for (const m of metodos) for (const o of [{ timeZone: 'UTC' }, { timeZone: 'Asia/Tokyo', timeZoneName: 'long' }, { year: 'numeric' }, { hour: '2-digit' }, { month: 'long', day: 'numeric' }, { weekday: 'short', hour: 'numeric', hour12: false }, { dateStyle: 'full' }, { timeStyle: 'short' }, { dateStyle: 'long', timeStyle: 'long' }, { fractionalSecondDigits: 3 }, { era: 'short' }]) {
  try { console.log(m, o, d[m]('es', o)); } catch (e) { console.log(m, o, String(e)); }
}
for (const idioma of [null, '', 'xx-', ['es', 5], [{}], ['es', null], 'es_ES', new String('en'), 'i-klingon', ['es', 'x_']]) {
  try { console.log(idioma, d.toLocaleString(idioma)); } catch (e) { console.log(idioma, String(e)); }
}
probar(() => d.toLocaleString('es', { year: 'x' }));
probar(() => d.toLocaleDateString('es', { year: null }));
probar(() => d.toLocaleTimeString('es', { hourCycle: 'h25' }));
probar(() => d.toLocaleString('es', null));
probar(() => d.toLocaleString('es', 5));
probar(() => new Date(NaN).toLocaleString('es', { year: 'x' }));
probar(() => new Date(NaN).toLocaleString('es-'));
probar(() => d.toLocaleString('es', { timeZone: 'Nada' }));
probar(() => d.toLocaleString('es', { timeZone: '' }));
probar(() => d.toLocaleString('es', { fractionalSecondDigits: 9 }));
probar(() => d.toLocaleString('es', { fractionalSecondDigits: 'a' }));
probar(() => d.toLocaleString('es', { localeMatcher: 'a' }));
probar(() => d.toLocaleString('es', { formatMatcher: 'a' }));
probar(() => d.toLocaleString('es', { timeZone: { toString() { throw new Error('mío'); } } }));
for (const m of metodos) {
  const leidas = [];
  d[m]('es', new Proxy({}, { get(_, k) { leidas.push(String(k)); } }));
  console.log(m, leidas.join());
}
// Sin opciones se aprovecha lo del último: que no se confundan.
for (let i = 0; i < 3; i++) console.log(d.toLocaleString('en'), d.toLocaleString(), d.toLocaleDateString('en'), d.toLocaleTimeString('en'), d.toLocaleString('en', {}));
console.log([d, [d], 1234.5, null, 'a'].toLocaleString(), [d, 1234.5].toLocaleString('en', { timeZone: 'UTC', minimumFractionDigits: 3 }));
