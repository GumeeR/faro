// `RegExp.escape` y las propiedades heredadas de Perl.
const ver = (f) => { try { return f(); } catch (e) { return String(e); } };
for (const t of ['', 'abc', '1a', '_a', 'ñandú', 'a.b*c+d?e', '^$\\()[]{}|/', ',-=<>#&!%:;@~\'`"', ' \t\n\v\f\r', '\u00a0\ufeff\u2028\u2029\u3000', '\ud800a\udc00', '💩', '-a', 'Zz', '9'])
  console.log(JSON.stringify(t), RegExp.escape(t), new RegExp('^' + RegExp.escape(t) + '$').test(t), new RegExp('^' + RegExp.escape(t) + '$', 'u').test(t), new RegExp('^' + RegExp.escape(t) + '$', 'v').test(t));
for (const x of [1, null, undefined, {}, new String('a'), ['a']]) console.log(ver(() => RegExp.escape(x)));

const estado = () => ['input', '$_', 'lastMatch', '$&', 'lastParen', '$+', 'leftContext', '$`', 'rightContext', "$'", '$1', '$2', '$3', '$9'].map((k) => RegExp[k]).join('|');
const pasos = {
  exec: () => /(\d)(\w)?/.exec('ab1c2'),
  falla: () => /z/.exec('nada'),
  test: () => /(x)|(y)/.test('--y--'),
  match: () => 'a1b2c3'.match(/([a-z])(\d)/g),
  matchVacio: () => 'zzz'.match(/a/g),
  replace: () => 'a1b2c3'.replace(/([a-z])(\d)/g, '$2$1'),
  replaceFn: () => 'uno dos'.replace(/(\w)(\w)/g, (m, a, b) => b + a + '<' + RegExp.$1 + '>'),
  search: () => 'hola mundo'.search(/(m)(u)/),
  split: () => 'a-b_c'.split(/(-)|(_)/),
  matchAll: () => [...'p1q2'.matchAll(/(\w)(\d)/g)].map(() => RegExp.$1),
  texto: () => 'abc'.replace('b', 'x') + 'a,b'.split(','),
  matchTexto: () => 'abcabc'.match('(b)(c)'),
  diez: () => /(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)(k)/.exec('abcdefghijkl'),
  entrada: () => { RegExp.input = 'otra'; },
  numero: () => { RegExp.$_ = 5; },
  otras: () => { RegExp.$1 = 'x'; RegExp.lastMatch = 'x'; },
};
// En Node, escribir en la consola también busca con expresiones regulares: hay que apuntarlo todo antes.
const todo = [estado()];
for (const [nombre, f] of Object.entries(pasos)) todo.push([nombre, ver(f), estado()]);
for (const linea of todo) console.log(linea);
console.log(ver(() => { RegExp.input = Symbol(); }));
const d = Object.getOwnPropertyDescriptor(RegExp, '$1');
console.log(d.get.name, d.set.name, d.enumerable, d.configurable, (/(q)/.exec('q'), class extends RegExp {}.$1));
