// `Intl.ListFormat` e `Intl.DisplayNames`.
const intentar = (f) => { try { const r = f(); return typeof r === 'object' && r !== null ? JSON.stringify(r) : JSON.stringify(r) ?? 'undefined'; } catch (e) { return String(e); } };
const ver = (...fs) => fs.forEach((f) => console.log(String(f).slice(6), '→', intentar(f)));
for (const l of ['es', 'en', 'fr', 'de', 'pt', 'it']) for (const type of ['conjunction', 'disjunction', 'unit']) for (const style of ['long', 'short', 'narrow']) {
  const f = new Intl.ListFormat(l, { type, style });
  console.log(JSON.stringify(f.resolvedOptions()), ['', 'a', 'a b', 'a b c', 'a b c d'].map((t) => f.format(t.split(' ').filter(Boolean))).join(' | '));
}
const f = new Intl.ListFormat('es'), o = new Intl.ListFormat('es', { type: 'disjunction' });
ver(
  () => f.format(), () => f.formatToParts(), () => f.format([]), () => f.format('aeiou'), () => f.format(new Set(['x', 'y'])), () => f.format(['pan', 'higos']), () => f.format(['a', 'hielo']), () => f.format(['a', 'Inés']), () => o.format(['siete', 'ocho']), () => o.format(['1', '8']), () => o.format(['1', '11']), () => o.format(['a', 'hola']),
  () => f.format([1]), () => f.format(['a', null]), () => f.format(['a', {}]), () => f.format(null), () => f.format(5), () => f.format({}), () => f.format([new String('a')]),
  () => f.formatToParts(['a', 'b', 'c']), () => f.formatToParts(['', '', '']), () => f.formatToParts(['a', '', 'b']), () => f.formatToParts(['', 'a']), () => f.formatToParts(['a', '']), () => f.formatToParts(['']), () => f.format(['\ud800', '\udc00']).length, () => f.formatToParts(['i', 'i']),
  () => f.format.call({}, []), () => Intl.ListFormat.prototype.formatToParts.call(1),
);
// Si algo no es un texto, la lista se cierra.
let cerrada = 0;
const lista = { [Symbol.iterator]: () => ({ next: () => ({ value: 3, done: false }), return: () => { cerrada++; return {}; } }) };
ver(() => f.format(lista), () => cerrada);

const D = (l, o) => new Intl.DisplayNames(l, o);
for (const l of ['es', 'en', 'fr', 'de', 'pt', 'it']) {
  const de = (type, codigos, mas) => { const d = D(l, { type, ...mas }); console.log(JSON.stringify(d.resolvedOptions()), codigos.map((c) => d.of(c)).join(' | ')); };
  de('language', ['es', 'es-MX', 'en-US', 'zh-Hant', 'pt-BR', 'fr-CH', 'es-419', 'de-AT', 'xx']);
  de('language', ['es-MX', 'zh-Hant-TW', 'en-GB'], { languageDisplay: 'standard', style: 'short' });
  de('region', ['ES', 'co', '419', 'US', 'XK', 'AA']);
  de('region', ['US', 'GB'], { style: 'narrow' });
  de('script', ['Latn', 'hant', 'Cyrl', 'Abcd']);
  de('currency', ['EUR', 'cop', 'USD', 'ZZZ', 'zzz']);
  de('currency', ['EUR', 'COP', 'USD'], { style: 'short', fallback: 'none' });
  de('calendar', ['gregory', 'buddhist', 'nada']);
  de('dateTimeField', ['era', 'year', 'quarter', 'month', 'weekOfYear', 'weekday', 'day', 'dayPeriod', 'hour', 'minute', 'second', 'timeZoneName']);
}
ver(
  () => D(), () => D('es'), () => D('es', {}), () => D('es', 5), () => D('es', { type: 'x' }), () => D('es', { type: 'region' }).of(), () => D('es', { type: 'region' }).of('x'), () => D('es', { type: 'region' }).of(''), () => D('es', { type: 'language' }).of('es_ES'), () => D('es', { type: 'language' }).of('ES-mx'),
  () => D('es', { type: 'currency' }).of('eu'), () => D('es', { type: 'script' }).of('Lat'), () => D('es', { type: 'dateTimeField' }).of('siglo'), () => D('es', { type: 'calendar' }).of('!'), () => D('es', { type: 'region', fallback: 'none' }).of('AA'), () => D('es', { type: 'language', fallback: 'none' }).of('xx'), () => D('es', { type: 'region' }).of(Symbol()),
  () => D('es', { type: 'region' }).of.call({}, 'ES'),
);
