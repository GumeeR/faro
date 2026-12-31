// Quién lee y quién escribe `lastIndex`, con cada combinación de `g`, `y` y `u`.
const ver = (nombre, f) => { let r; try { r = f(); } catch (e) { r = String(e); } console.log(nombre, r); };

for (const marcas of ['', 'g', 'y', 'gy', 'u', 'gu', 'yu', 'gyu', 'v']) {
  for (const inicio of [0, 1, 2, 5, 6, 7, -1, NaN, 1.9, '2', null, undefined, Infinity]) {
    const re = new RegExp('a|(?=b)', marcas);
    re.lastIndex = inicio;
    const m = re.exec('xaabxa');
    console.log(JSON.stringify(marcas), inicio, m && [m[0], m.index], re.lastIndex);
  }
}

// Parejas de sustitutos.
for (const marcas of ['g', 'gu', 'y', 'yu', 'gv']) {
  for (let i = 0; i < 6; i++) {
    const re = new RegExp('.', marcas);
    re.lastIndex = i;
    const m = re.exec('a💩b💩');
    console.log(marcas, i, m && [escape(m[0]), m.index], re.lastIndex);
  }
}

// Coincidencias vacías.
console.log('💩a'.match(/(?:)/g).length, '💩a'.match(/(?:)/gu).length, '💩a'.replace(/(?:)/g, '-') === '-\ud83d-\udca9-a-', '💩a'.replace(/(?:)/gu, '-'));
console.log('aab'.match(/a*?/g), 'aab'.match(/a*/g), 'aab'.replace(/a*/g, '[$&]'), 'aab'.replace(/x*/y, '[$&]'), 'baa'.replace(/a*/gy, '[$&]'));
console.log([...'aab'.matchAll(/a*?/g)].map((m) => m.index), [...'💩'.matchAll(/(?:)/gu)].map((m) => m.index), [...'💩'.matchAll(/(?:)/g)].map((m) => m.index));

// Cuándo se convierte y cuándo no se puede escribir.
ver('se lee sin g', () => { const re = /a/; let n = 0; re.lastIndex = { valueOf() { n++; return 7; } }; const m = re.exec('a'); return [m.index, n, typeof re.lastIndex]; });
ver('se lee con g', () => { const re = /a/g; let n = 0; re.lastIndex = { valueOf() { n++; return 1; } }; const m = re.exec('aa'); return [m.index, n, re.lastIndex]; });
ver('símbolo', () => { const re = /a/g; re.lastIndex = Symbol('x'); return re.exec('a'); });
ver('bigint', () => { const re = /a/; re.lastIndex = 1n; return re.test('a'); });
ver('match lo pone a cero', () => { const re = /a/g; re.lastIndex = { valueOf() { throw 1; } }; return ['aa'.match(re), re.lastIndex]; });
ver('search lo conserva', () => { const re = /b/g; const o = { valueOf() { throw 1; } }; re.lastIndex = o; return ['ab'.search(re), re.lastIndex === o]; });
ver('search y -0', () => { const re = /b/y; re.lastIndex = -0; return ['ab'.search(re), Object.is(re.lastIndex, -0)]; });
ver('search con y', () => { const re = /b/y; re.lastIndex = 1; return ['ab'.search(re), re.lastIndex]; });
ver('replace con y', () => { const re = /a/y; const r = []; re.lastIndex = 1; for (let i = 0; i < 4; i++) r.push('aaa'.replace(re, '_') + re.lastIndex); return r; });
ver('replace sin g no lo toca', () => { const re = /a/; re.lastIndex = 5; return ['aa'.replace(re, '_'), re.lastIndex]; });
ver('split no lo toca', () => { const re = /,/g; re.lastIndex = 2; return ['a,b,c'.split(re), re.lastIndex]; });
ver('matchAll lo copia', () => { const re = /a/g; re.lastIndex = 1; const r = [...'aaa'.matchAll(re)].map((m) => m.index); return [r, re.lastIndex]; });
for (const marcas of ['', 'g', 'y']) {
  const re = Object.freeze(new RegExp('a', marcas));
  ver('congelada ' + marcas + ' exec', () => re.exec('ba'));
  ver('congelada ' + marcas + ' test', () => re.test('b'));
  ver('congelada ' + marcas + ' match', () => 'ba'.match(re));
  ver('congelada ' + marcas + ' replace', () => 'ba'.replace(re, 'x'));
  ver('congelada ' + marcas + ' search', () => 'ba'.search(re));
  ver('congelada ' + marcas + ' split', () => 'bac'.split(re));
  ver('congelada ' + marcas + ' replaceAll', () => 'bac'.replaceAll(re, 'x'));
}
const re = /a/;
console.log(Object.getOwnPropertyDescriptors(re), Object.keys(re), delete re.lastIndex, JSON.stringify(re));
ver('estricto', () => { 'use strict'; delete re.lastIndex; });
Object.defineProperty(re, 'lastIndex', { value: 3, writable: false });
ver('solo lectura', () => { 'use strict'; re.lastIndex = 1; });
ver('compile', () => re.compile('b'));
