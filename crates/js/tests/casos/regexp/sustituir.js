// `replace` y `replaceAll` con expresiones regulares.
const ver = (nombre, f) => { let r; try { r = f(); } catch (e) { r = String(e); } console.log(nombre, r); };
const t = 'uno-dos-tres';
for (const s of ['$', '$$', '$&', '[$`]', "[$']", '$1', '$01', '$001', '$10', '$2', '$02', '$3', '$0', '$00', '$<n>', '$<', '$<x', '$<>', '$$1', '$1$2$1', '$-', '$&$', '\\$1', '$11', '$20'])
  console.log(s, t.replace(/(\w)(-)/, s), t.replace(/(?<n>\w)(-)/g, s), t.replace(/-/, s), t.replace('-', s), t.replaceAll('-', s));
console.log('abcdefghijkl'.replace(/(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)(k)/, '$11|$10|$1|$12|$011|$9$8'));
console.log('ab'.replace(/(a)|(b)/g, '[$1$2]'), 'x'.replace(/(?<a>y)?x/, '<$<a>|$1>'), 'aa'.replace(/a/g, '$`-'), 'aa'.replace(/(?<$>a)/g, '$<$>$<b>'));

// Funciones: qué reciben y qué se hace con lo que devuelven.
ver('argumentos', () => { const a = []; 'xaby'.replace(/(a)(b)?(c)?/g, (...r) => { a.push(r); }); return a; });
ver('con nombres', () => { let a; 'xaby'.replace(/(?<p>a)(?<q>z)?/, (...r) => { a = r; }); return a; });
ver('devuelve', () => 'abcdef'.replace(/./g, (c) => ({ a: 1, b: null, c: undefined, d: '$&', e: [1, 2] })[c]));
ver('símbolo', () => 'a'.replace(/a/, () => Symbol()));
ver('this', () => 'a'.replace(/a/, function () { 'use strict'; return typeof this; }) + 'a'.replace(/a/, function () { return this === globalThis; }));
ver('lastIndex dentro', () => { const re = /a/g, v = []; 'aaa'.replace(re, () => { v.push(re.lastIndex); re.lastIndex = 1; }); return [v, re.lastIndex]; });
ver('cambia exec dentro', () => { const re = /a/g; return 'aaa'.replace(re, () => { re.exec = () => null; return 'b'; }); });
ver('compile dentro', () => { const re = /a/g; return 'aab'.replace(re, () => { re.compile('b', 'g'); return 'c'; }) + 'aab'.replace(re, 'x'); });
ver('lanza', () => { const re = /a/g; try { 'aaa'.replace(re, () => { throw 'ay'; }); } catch (e) { return [e, re.lastIndex]; } });
ver('anidado', () => 'a1b2'.replace(/[a-z]\d/g, (m) => m.replace(/\d/, (d) => d * 2).replace(/[a-z]/, (l) => l.toUpperCase())));

// Orden de las conversiones.
const orden = [];
const texto = (n, v) => ({ toString() { orden.push(n); return v; } });
ver('orden', () => [String.prototype.replace.call(texto('this', 'aba'), /b/, texto('por', '[$&]')), orden.splice(0)]);
ver('orden sin patrón', () => [String.prototype.replace.call(texto('this', 'aba'), texto('qué', 'b'), texto('por', '[$&]')), orden.splice(0)]);
ver('replaceAll sin g', () => 'a'.replaceAll(/a/, 'b'));
ver('replaceAll', () => 'a.b.c'.replaceAll(/\./g, '-'));
ver('replaceAll marcas nulas', () => 'a'.replaceAll({ [Symbol.match]: 1, flags: null }, 'b'));
ver('replaceAll fingida', () => 'a'.replaceAll({ [Symbol.match]: 1, flags: 'g', toString: () => 'a' }, 'b'));
ver('nulo', () => String.prototype.replace.call(null, /a/, 'b'));
ver('unicode', () => '💩x💩'.replace(/./gu, '[$&]') + ' ' + '💩x'.replace(/./g, '-') + ' ' + 'İı'.replace(/i/giu, '_') + 'ſK'.replace(/[sk]/giu, '_') + 'ſK'.replace(/[sk]/gi, '_'));
ver('largo', () => 'ab'.repeat(5000).replace(/a/g, 'xyz').length + 'ab'.repeat(5000).replace(/(a)(b)/g, (m, a, b) => b + a).lastIndexOf('ba'));
