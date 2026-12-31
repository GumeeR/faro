// `Intl.Collator`.
const intentar = (f) => { try { return String(f()); } catch (e) { return String(e); } };
const ver = (...fs) => fs.forEach((f) => console.log(String(f).slice(6), '→', intentar(f)));
const C = (l, o) => new Intl.Collator(l, o);
const palabras = ['ñu', 'nz', 'na', 'Ana', 'ana', 'ANA', 'aná', 'co-op', 'coop', 'a10', 'a9', 'a 1', 'ß', 'ss', 'Zoë', 'zoe', '', '-', '1', 'ch', 'cz'];
for (const [l, o] of [
  ['es'], ['en'], ['de', { numeric: true }], ['es', { sensitivity: 'base' }], ['fr', { sensitivity: 'accent' }], ['it', { sensitivity: 'case' }], ['es', { ignorePunctuation: true }], ['es', { caseFirst: 'upper' }], ['es', { usage: 'search' }],
  ['es-u-kn'], ['es-u-kn-true'], ['es-u-kn-false'], ['es-u-kn-xxx'], ['es-u-kf'], ['es-u-kf-upper'], ['es-u-kf-xxx'], ['es-u-kn-kf-lower'], ['es-u-kn', { numeric: false }], ['es-u-kn', { numeric: true }], ['es-u-kf-upper', { caseFirst: 'lower' }], ['es-u-kf-upper', { caseFirst: 'upper' }], ['es-CO-u-nu-arab'], [undefined], ['es', { numeric: 'false' }], ['es', { sensitivity: undefined }],
]) {
  const c = C(l, o);
  console.log(JSON.stringify([l, o]), JSON.stringify(c.resolvedOptions()));
  console.log([...palabras].sort(c.compare).join(' '), c.compare('a', 'á'), c.compare('a', 'A'), c.compare('n', 'ñ'), c.compare('2', '10'));
}
const c = C('es');
console.log(c.compare.name === '', c.compare.length, c.compare === c.compare, 'prototype' in c.compare, c.compare === C('es').compare);
ver(() => c.compare(), () => c.compare('undefined'), () => c.compare(1, 2), () => c.compare('a', Symbol()), () => c.compare({ toString() { throw new Error('a'); } }, Symbol()), () => c.compare.call(null, 'b', 'a'), () => new c.compare(), () => Intl.Collator.prototype.compare, () => Intl.Collator.prototype.resolvedOptions.call({}), () => C('es', { sensitivity: 'x' }), () => C('es', { ignorePunctuation: 'x' }).resolvedOptions().ignorePunctuation);
