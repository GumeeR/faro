// Expresiones con métodos cambiados: la norma dice qué se lee y en qué orden.
const ver = (nombre, f) => { let r; try { r = f(); } catch (e) { r = String(e); } console.log(nombre, r); };
const espia = (re, diario) => new Proxy(re, {
  get(t, k) { diario.push('get ' + String(k)); const v = Reflect.get(t, k, t); return typeof v === 'function' ? v.bind(t) : v; },
  set(t, k, v) { diario.push('set ' + String(k) + ' ' + v); return Reflect.set(t, k, v, t); },
});
const usos = {
  match: (re) => 'aab'.match(re), matchAll: (re) => [...'aab'.matchAll(re)].length, replace: (re) => 'aab'.replace(re, '[$&]'),
  replaceAll: (re) => 'aab'.replaceAll(re, '[$&]'), search: (re) => 'aab'.search(re), split: (re) => 'xaaby'.split(re), test: (re) => RegExp.prototype.test.call(re, 'aab'),
};
for (const marcas of ['', 'g', 'gu', 'y']) for (const [n, f] of Object.entries(usos)) {
  const diario = [];
  ver(n + ' ' + marcas, () => f(espia(new RegExp('a', marcas), diario)));
  console.log('   ' + diario.join(', '));
}

// Sobre los métodos, llamados con un objeto cualquiera.
const proto = RegExp.prototype;
const hacer = (resultados, marcas) => ({ flags: marcas, lastIndex: 0, exec() { return resultados.shift() ?? null; } });
ver('replace desordenado', () => proto[Symbol.replace].call(hacer([{ index: 3, 0: 'd', length: 1 }, { index: 1, 0: 'b', length: 1 }, { index: 5, 0: 'f', length: 1 }], 'g'), 'abcdefg', '<$&>'));
ver('replace fuera', () => proto[Symbol.replace].call(hacer([{ index: 99, 0: 'zzzz', length: 1 }], ''), 'abc', '<$&|$`|$\'>'));
ver('replace negativo', () => proto[Symbol.replace].call(hacer([{ index: -5, 0: 'q', length: 3, 1: 7, 2: null }], ''), 'abc', '<$&|$1|$2|$3>'));
ver('replace con groups', () => proto[Symbol.replace].call(hacer([{ index: 0, 0: 'a', length: 1, groups: { n: 5, x: null } }], ''), 'abc', '$<n>$<x>$<y>'));
ver('replace con groups texto', () => proto[Symbol.replace].call(hacer([{ index: 0, 0: 'a', length: 1, groups: 'hola' }], ''), 'abc', '$<length>'));
ver('replace con groups nulo', () => proto[Symbol.replace].call(hacer([{ index: 0, 0: 'a', length: 1, groups: null }], ''), 'abc', '$<x>'));
ver('replace función', () => proto[Symbol.replace].call(hacer([{ index: 1, 0: 'b', length: 2, 1: 9, groups: 3 }], ''), 'abc', (...a) => JSON.stringify(a)));
ver('match', () => proto[Symbol.match].call(hacer([{ 0: 1 }, { 0: '' }, { 0: null }], 'g'), 'abc'));
ver('search', () => proto[Symbol.search].call(hacer([{ index: 'x' }], ''), 'abc'));
ver('exec raro', () => proto[Symbol.match].call(hacer([undefined, 5], ''), 'abc'));
ver('exec número', () => proto.test.call({ exec: () => 5 }, 'abc'));
ver('exec undefined', () => proto.test.call({ exec: () => undefined }, 'abc'));

// Un `exec` propio.
const contar = (re) => { let n = 0; re.exec = function (t) { n++; return RegExp.prototype.exec.call(this, t); }; re.veces = () => n; return re; };
for (const [n, f] of Object.entries(usos)) { const re = contar(/a/g); ver('exec propio ' + n, () => [f(re), re.veces(), re.lastIndex]); }
const mudas = Object.defineProperty(/a/g, 'flags', { value: '' });
ver('flags propio', () => ['aaa'.match(mudas), 'aaa'.replace(mudas, 'b'), mudas.lastIndex]);
const falsaGlobal = Object.defineProperty(/a/, 'flags', { value: 'g' });
ver('global de mentira', () => { let n = 0; falsaGlobal.exec = function (t) { return n++ < 3 ? /a/.exec(t) : null; }; return 'aaa'.match(falsaGlobal); });
ver('Symbol.match nulo', () => { const re = /a/g; re[Symbol.replace] = null; return 'x/a/g'.replace(re, 'y'); });
ver('Symbol.split indefinido', () => { const re = /,/; re[Symbol.split] = undefined; return 'a,b/,/c'.split(re); });
ver('Symbol.search mal', () => { const re = /,/; re[Symbol.search] = 5; return 'a'.search(re); });

// Subclases y `Symbol.species`.
class R extends RegExp {
  static creadas = [];
  constructor(p, f) { super(p, f); R.creadas.push([String(p), f]); }
  exec(t) { const m = super.exec(t); if (m) m[0] = m[0].toUpperCase(); return m; }
  [Symbol.replace](t, r) { return '«' + super[Symbol.replace](t, r) + '»'; }
}
for (const [n, f] of Object.entries(usos)) { R.creadas = []; ver('R ' + n, () => [f(new R('a', 'g')), R.creadas]); }
class S extends RegExp { static get [Symbol.species]() { return RegExp; } }
ver('species', () => ['a-b'.split(new S('-')), [...'aa'.matchAll(new S('a', 'g'))].length]);
ver('species mal', () => { const re = /a/; re.constructor = { [Symbol.species]: 5 }; return 'a'.split(re); });
ver('constructor mal', () => { const re = /a/; re.constructor = 5; return 'a'.split(re); });
ver('constructor indefinido', () => { const re = /a/; re.constructor = undefined; return 'bab'.split(re); });
ver('species da otra cosa', () => { const re = /a/; re.constructor = { [Symbol.species]: function () { return { exec: () => null }; } }; return 'bab'.split(re); });
