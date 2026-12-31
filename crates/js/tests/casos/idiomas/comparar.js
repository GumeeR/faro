// `localeCompare`: el orden alfabético.
const probar = (f) => { try { console.log(String(f).slice(6), '→', f()); } catch (e) { console.log(String(f).slice(6), '→', String(e)); } };
const palabras = 'Zoe ñu Ana nube ágora oso Agua nandú ñandú NANDÚ Ñandú cote coté côte côté Cote zapato última Último 10 9 2 1a a1 a10 a2 _x -y (z) ~ $ € á a A Á ä æ ae œ ß ss straße strasse co-op coop co_op résumé resume Resume été ete . , ; ! ? ¿ ¡'.split(' ');
console.log([...palabras].sort((a, b) => a.localeCompare(b)).join(' '));
console.log([...palabras].sort((a, b) => a.localeCompare(b, 'en')).join(' '));
console.log([...palabras].sort((a, b) => a.localeCompare(b, 'es', { numeric: true, caseFirst: 'upper' })).join(' '));
console.log([...palabras].sort((a, b) => a.localeCompare(b, ['es-MX', 'en'], { ignorePunctuation: true })).join(' '));
const pares = [['a', 'b'], ['b', 'a'], ['a', 'a'], ['a', 'A'], ['a', 'á'], ['A', 'á'], ['', 'a'], ['', ''], ['é', 'e\u0301'], ['ñ', 'n\u0303'], ['nz', 'ñ'], ['a\0', 'a'], ['a b', 'ab'], ['a2', 'a10'], ['Ａ', 'A'], ['я', 'а'], ['α', 'a'], ['中', 'a'], ['😀', 'a']];
for (const [a, b] of pares) console.log(JSON.stringify([a, b]), a.localeCompare(b), a.localeCompare(b, 'en'), ...['base', 'accent', 'case', 'variant'].map((sensitivity) => a.localeCompare(b, 'es', { sensitivity })), a.localeCompare(b, 'es-u-kn-kf-upper'), a.localeCompare(b, 'es-u-kn', { numeric: false }));

const leidas = [];
'a'.localeCompare('b', 'es', new Proxy({}, { get(_, k) { leidas.push(String(k)); } }));
console.log(leidas.join());
probar(() => 'a'.localeCompare());
probar(() => 'undefined'.localeCompare());
probar(() => 'null'.localeCompare(null));
probar(() => String.prototype.localeCompare.call(null, 'a'));
probar(() => String.prototype.localeCompare.call(12, '12'));
probar(() => 'a'.localeCompare(Symbol()));
probar(() => 'a'.localeCompare('b', 'x-'));
probar(() => 'a'.localeCompare('b', null));
probar(() => 'a'.localeCompare('b', 5));
probar(() => 'a'.localeCompare('b', 'es', null));
probar(() => 'a'.localeCompare('b', 'es', { usage: 'x' }));
probar(() => 'a'.localeCompare('b', 'es', { sensitivity: 'x' }));
probar(() => 'a'.localeCompare('b', 'es', { collation: 'x' }));
probar(() => 'a'.localeCompare('b', 'es', { collation: 'xyz' }));
probar(() => 'a'.localeCompare('b', 'es', { caseFirst: 'x' }));
probar(() => 'a'.localeCompare('A', 'es', { caseFirst: 'false' }));
// Con el principio igual, y sin él.
for (const [a, b] of [['canción', 'cancion'], ['canción a', 'cancion b'], ['año', 'anos'], ['peña', 'penar'], ['Straße', 'Strasse'], ['a-', 'a'], ['x1', 'x10'], ['x9', 'x10'], ['coté x', 'cote y'], ['aæ', 'aae'], ['ab\u00ad', 'ab']])
  console.log(a, b, a.localeCompare(b), b.localeCompare(a), a.localeCompare(b, 'en', { numeric: true }), a.localeCompare(b, 'es', { sensitivity: 'base' }), ('😀' + a).localeCompare('😀' + b));
