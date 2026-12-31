// Formas de crear una expresión regular, `source`, `flags` y `toString`.
const ver = (nombre, f) => { let r; try { r = f(); } catch (e) { r = String(e); } console.log(nombre, r); };
console.log(new RegExp(), RegExp(undefined, undefined), new RegExp(''), new RegExp(null), new RegExp(12), new RegExp([1, 2]), new RegExp({}), new RegExp(/a/g), new RegExp(/a/g, 'i'), new RegExp(/a/g, ''), RegExp('a', undefined));
const re = /x/g;
console.log(RegExp(re) === re, new RegExp(re) === re, RegExp(re, 'g') === re, RegExp(re, undefined) === re);
re.constructor = Object;
console.log(RegExp(re) === re, RegExp(re) instanceof RegExp);
for (const p of ['/', '\\/', '[/]', '[/', '\n', '\\\n', '\r\u2028\u2029', '\\\u2028', '[\n]', '\\\\/', '[\\]/]/', 'a/b/c', '\\[/', 'ñ/💩', ']/', '[[]/', '()/'])
  ver(JSON.stringify(p), () => { const r = new RegExp(p); return [r.source, String(r), JSON.stringify(eval(String(r)).source) === JSON.stringify(r.source)]; });
for (const p of ['(', ')', '[', '\\', '*', 'a**', '(?<a', '(?<a>)(?<a>)', '{1}', 'a{2,1}', '(?a)', '[b-a]', '(?<=a)*', '\\k<a>(?<b>)', '+', '(?:', '(?<1>)'])
  ver(p, () => new RegExp(p));
for (const p of ['\\-', '{', 'a{', '\\u{110000}', '\\p{Nada}', '\\c', '\\1', '(?=a)*', '\\k', ']', '\\p', '[\\d-a]']) ver('u ' + p, () => new RegExp(p, 'u'));
for (const p of ['[a--b&&c]', '[(]', '[a-z&&&]', '[^\\p{RGI_Emoji}]', '[a||b]']) ver('v ' + p, () => new RegExp(p, 'v'));
for (const f of ['gimsuyd', 'gimsvyd', 'ydsmig', 'gg', 'x', 'uv', 'G', 'g ', ' ', null, 1, {}, ['g'], '\u0000', 'ⓖ']) ver('marcas ' + String(f), () => new RegExp('a', f).flags);
ver('marcas símbolo', () => new RegExp('a', Symbol()));
ver('patrón símbolo', () => new RegExp(Symbol()));

// Lo que se hace pasar por una expresión regular.
const falsa = { [Symbol.match]: true, source: 's/', flags: 'g', constructor: RegExp };
console.log(RegExp(falsa) === falsa, new RegExp(falsa), new RegExp(falsa, 'i'));
const orden = [];
const espia = new Proxy({ constructor: 1, source: 'a', flags: 'i' }, { get(t, k) { orden.push(String(k)); return k === Symbol.match ? 1 : t[k]; } });
console.log(RegExp(espia), orden.splice(0), new RegExp(espia, { toString() { orden.push('toString'); return 'm'; } }), orden);
const sin = /a/g; sin[Symbol.match] = false;
console.log(RegExp(sin) === sin, RegExp(sin), '/a/g'.includes(sin), '/a/g'.startsWith(sin));
for (const m of ['includes', 'startsWith', 'endsWith']) ver(m, () => 'a'[m](/a/));

// `compile`
const c = /a/g; c.lastIndex = 3;
console.log(c.compile('b', 'i') === c, c, c.lastIndex, c.compile(/z/y), c.compile(), c.compile(undefined, 'g'));
ver('compile con marcas', () => c.compile(/a/, 'g'));
ver('compile mal', () => c.compile('('));
ver('compile marcas mal', () => c.compile('a', 'gg'));
console.log(c);

// Los que leen las marcas y el patrón.
const proto = RegExp.prototype;
for (const k of ['dotAll', 'flags', 'global', 'hasIndices', 'ignoreCase', 'multiline', 'source', 'sticky', 'unicode', 'unicodeSets']) {
  const { get } = Object.getOwnPropertyDescriptor(proto, k);
  console.log(k, /a/dgimsuy[k], proto[k]);
  for (const x of [{}, 1, undefined, Object.create(proto), Object.create(/a/g)]) ver('  ' + typeof x, () => get.call(x));
}
ver('flags genérico', () => Object.getOwnPropertyDescriptor(proto, 'flags').get.call({ global: 1, sticky: 'x', hasIndices: [], unicode: 0 }));
ver('flags genérico', () => Object.getOwnPropertyDescriptor(proto, 'flags').get.call({ unicode: 1, unicodeSets: 1, sticky: 1 }) + ' ' + Object.assign(/a/vy, { x: 1 }).flags);
const leidas = [];
Object.getOwnPropertyDescriptor(proto, 'flags').get.call(new Proxy({}, { get(t, k) { leidas.push(k); } }));
console.log(leidas, String(proto), proto.toString.call({ source: 1, flags: null }), proto.toString.call({}));
console.log(Object.prototype.toString.call(/a/), typeof /a/, /a/ instanceof RegExp, Object.prototype.toString.call(proto));
console.log(RegExp.length, RegExp.name, RegExp[Symbol.species] === RegExp, Object.keys(RegExp), Object.keys(proto));

class Sub extends RegExp { constructor(p, f) { super(p, f); this.mia = 1; } get [Symbol.toStringTag]() { return 'Sub'; } }
const s = new Sub('a/', 'g');
console.log(s, s instanceof RegExp, String(s), Object.prototype.toString.call(s), Object.getOwnPropertyNames(s));
