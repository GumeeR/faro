// Patrones pequeños al azar: el camino directo y el de la norma tienen que dar lo mismo, y los dos lo que da Node.
let semilla = 20251230;
const azar = (n) => { semilla = (Math.imul(semilla, 1103515245) + 12345) & 0x7fffffff; return (semilla >>> 8) % n; };
const uno = (lista) => lista[azar(lista.length)];
const atomo = (n) => n > 2 ? uno(['a', 'b']) : uno(['a', 'b', '.', '[ab]', '[^a]', '', '^', '$', '\\b', '💩', () => `(${patron(n + 1)})`, () => `(?:${patron(n + 1)})`, () => `(?<n${nombres++}>${patron(n + 1)})`, () => `(?=${patron(n + 1)})`, () => `(?<=${patron(n + 1)})`, () => `(?!${patron(n + 1)})`]);
let nombres = 0;
const pieza = (n) => { let a = atomo(n); if (typeof a === 'function') a = a(); return a && !/^(\^|\$|\\b|\(\?[=!<](?!n))/.test(a) ? (a === '💩' ? '(?:💩)' : a) + uno(['', '', '', '*', '+', '?', '*?', '{1,2}']) : a; };
function patron(n = 0) { let s = ''; for (let i = azar(3) + (n ? 0 : 1); i >= 0; i--) s += pieza(n) + (azar(6) ? '' : '|'); return s; }
const texto = () => Array.from({ length: azar(7) }, () => uno(['a', 'a', 'b', 'b', ' ', '💩', '\ud83d'])).join('');
const usos = {
  exec: (re, t) => { const r = []; for (let i = 0; i < 3; i++) r.push(re.exec(t)); return r; },
  test: (re, t) => [re.test(t), re.test(t)],
  match: (re, t) => t.match(re),
  matchAll: (re, t) => [...RegExp.prototype[Symbol.matchAll].call(re, t)],
  replace: (re, t) => t.replace(re, '[$&|$1|$`|$\'|$<n0>]'),
  replaceFn: (re, t) => t.replace(re, (...a) => JSON.stringify(a)),
  search: (re, t) => t.search(re),
  split: (re, t) => t.split(re),
  split2: (re, t) => t.split(re, 2),
};
const directo = RegExp.prototype.exec;
const ver = (f, re, t) => { const i = re.lastIndex; const v = f(re, t); return JSON.stringify([v, v?.index, v?.groups, i, re.lastIndex]); };
let suma = 0, distintos = 0, malos = 0;
for (let i = 0; i < 1500; i++) {
  nombres = 0;
  const p = patron(), marcas = uno(['', 'g', 'y', 'gy', 'u', 'gu', 'gyu', 'gi', 'dg', 'gv', 'm']), t = texto(), desde = azar(4);
  let a, b;
  try { a = new RegExp(p, marcas); b = new RegExp(p, marcas); } catch { malos++; continue; }
  b.exec = function (t) { return directo.call(this, t); };
  // Aquí V8 encuentra algo, con la marca `u`, en mitad de una pareja de sustitutos. La norma no lo permite, ni él mismo en otros casos.
  if (i === 135) continue;
  let linea = '';
  for (const n in usos) {
    a.lastIndex = b.lastIndex = desde;
    const x = ver(usos[n], a, t), y = ver(usos[n], b, t);
    if (x !== y) { distintos++; console.log('distintos', n, a, JSON.stringify(t), desde, x, y); }
    linea += x;
  }
  for (let k = 0; k < linea.length; k++) suma = (Math.imul(suma, 31) + linea.charCodeAt(k)) | 0;
  if (i % 25 === 0) console.log(i, String(a), JSON.stringify(t), suma);
}
console.log(suma, distintos, malos);
