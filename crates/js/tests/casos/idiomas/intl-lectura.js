// En qué orden se leen las opciones, y hasta dónde se llega cuando algo está mal.
const espia = (valores = {}) => {
  const leidas = [];
  const opciones = new Proxy({}, {
    get: (_, clave) => { leidas.push(String(clave)); return valores[clave]; },
    has: () => { leidas.push('has'); return true; },
  });
  return [opciones, leidas];
};
const probar = (nombre, valores, lengua = 'es') => {
  const [opciones, leidas] = espia(valores);
  let fin = 'bien';
  try { new Intl[nombre](lengua, opciones); } catch (e) { fin = String(e); }
  console.log(`${nombre} ${JSON.stringify(valores ?? {})}: ${leidas.join(' ')} → ${fin}`);
};
for (const nombre of ['NumberFormat', 'DateTimeFormat', 'PluralRules', 'RelativeTimeFormat', 'ListFormat', 'DisplayNames', 'Collator', 'Segmenter', 'DurationFormat', 'Locale']) {
  probar(nombre);
  probar(nombre, { localeMatcher: 'otro' });
  probar(nombre, { numberingSystem: 'x' });
  if (nombre === 'Locale') continue;
  const [opciones, leidas] = espia({ localeMatcher: 'lookup' });
  Intl[nombre].supportedLocalesOf(['es', 'xx'], opciones);
  console.log(leidas.join());
  for (const f of [() => Intl[nombre].supportedLocalesOf('es', { localeMatcher: 'no' }), () => Intl[nombre].supportedLocalesOf('es', null), () => new Intl[nombre]('es', null), () => new Intl[nombre]('es', 5), () => new Intl[nombre]('es'), () => new Intl[nombre]('es', () => 1)]) {
    try { console.log(String(f())); } catch (e) { console.log(String(e)); }
  }
}
probar('NumberFormat', { style: 'no' });
probar('NumberFormat', { style: 'currency' });
probar('NumberFormat', { currency: 'euro' });
probar('NumberFormat', { style: 'unit' });
probar('NumberFormat', { unit: 'palmo' });
probar('NumberFormat', { minimumIntegerDigits: 0 });
probar('NumberFormat', { roundingIncrement: 3 });
probar('NumberFormat', { roundingIncrement: 5 });
probar('NumberFormat', { roundingIncrement: 5, maximumFractionDigits: 2, minimumFractionDigits: 2 });
probar('NumberFormat', { roundingIncrement: 5, maximumFractionDigits: 2, minimumFractionDigits: 1 });
probar('NumberFormat', { roundingIncrement: 5, maximumSignificantDigits: 2 });
probar('NumberFormat', { minimumFractionDigits: 200 });
probar('NumberFormat', { minimumFractionDigits: 5, maximumFractionDigits: 2 });
probar('NumberFormat', { minimumFractionDigits: 200, maximumSignificantDigits: 3 });
probar('NumberFormat', { minimumFractionDigits: 200, maximumSignificantDigits: 3, roundingPriority: 'morePrecision' });
probar('NumberFormat', { maximumSignificantDigits: 22 });
probar('NumberFormat', { roundingMode: 'x' });
probar('NumberFormat', { useGrouping: 'x' });
probar('NumberFormat', { signDisplay: 'x' });
probar('DateTimeFormat', { calendar: '!' });
probar('DateTimeFormat', { timeZone: 'Luna/Mar' });
probar('DateTimeFormat', { hourCycle: 'h13' });
probar('DateTimeFormat', { fractionalSecondDigits: 4 });
probar('DateTimeFormat', { formatMatcher: 'x' });
probar('DateTimeFormat', { dateStyle: 'full', year: 'numeric' });
probar('DateTimeFormat', { timeStyle: 'full', timeZoneName: 'short' });
probar('PluralRules', { type: 'x' });
probar('PluralRules', { maximumFractionDigits: 101 });
probar('RelativeTimeFormat', { numeric: 'x' });
probar('ListFormat', { type: 'x' });
probar('DisplayNames', { type: 'language' });
probar('DisplayNames', { type: 'region', languageDisplay: 'x' });
probar('DisplayNames', { style: 'x' });
probar('Collator', { usage: 'x' });
probar('Collator', { collation: '!' });
probar('Collator', { caseFirst: 'x' });
probar('Segmenter', { granularity: 'x' });
probar('DurationFormat', { style: 'x' });
probar('DurationFormat', { style: 'digital' });
probar('DurationFormat', { years: 'numeric' });
probar('DurationFormat', { hours: 'numeric', minutes: 'long' });
probar('DurationFormat', { milliseconds: '2-digit' });
probar('DurationFormat', { milliseconds: 'numeric', millisecondsDisplay: 'always' });
probar('DurationFormat', { fractionalDigits: 10 });
probar('DurationFormat', { hours: '2-digit', minutesDisplay: 'auto' });
probar('Locale', { language: 'x' });
probar('Locale', { script: 'x' });
probar('Locale', { region: 'x' });
probar('Locale', { calendar: '!' });
probar('Locale', { hourCycle: 'x' });
probar('Locale', { caseFirst: 'x' });
probar('Locale', { firstDayOfWeek: '!' });

// `new.target.prototype` va primero; después las etiquetas, y al final las opciones.
const orden = [];
const clase = new Proxy(function () {}, { get: (f, clave) => { orden.push(String(clave)); return f[clave]; } });
const lista = new Proxy(['es', 'fr'], { get: (l, clave) => { orden.push('lista.' + String(clave)); return l[clave]; }, has: (l, clave) => { orden.push('lista?' + String(clave)); return clave in l; } });
Reflect.construct(Intl.Collator, [lista, { get usage() { orden.push('usage'); } }], clase);
console.log(orden.join(' '));
// Y sin opciones, el prototipo de Object no cuenta en los servicios más nuevos.
Object.prototype.style = 'long';
Object.prototype.type = 'unit';
Object.prototype.granularity = 'word';
console.log(new Intl.ListFormat('es').resolvedOptions().type, new Intl.Segmenter('es').resolvedOptions().granularity, new Intl.PluralRules('es').resolvedOptions().type);
delete Object.prototype.style; delete Object.prototype.type; delete Object.prototype.granularity;
