// En qué orden convierten sus argumentos los métodos de String, y qué pasa si alguno falla.
const log = [];
const text = (name, value) => ({
  toString() { log.push(name + ':texto'); return value; },
  valueOf() { log.push(name + ':valor'); return value; },
});
const run = (name, f) => {
  let result;
  try { result = JSON.stringify(f()); } catch (e) { result = e.name + ': ' + e.message; }
  console.log(name, '→', result, log.join(' '));
  log.length = 0;
};
const self = text('this', 'abcabc');
const call = (method, ...args) => String.prototype[method].call(self, ...args);
run('at', () => call('at', text('i', 1)));
run('charAt', () => call('charAt', text('i', 1)));
run('charCodeAt', () => call('charCodeAt', text('i', 1)));
run('codePointAt', () => call('codePointAt', text('i', 1)));
run('concat', () => call('concat', text('a', 'x'), text('b', 'y')));
run('endsWith', () => call('endsWith', text('a', 'c'), text('b', 3)));
run('includes', () => call('includes', text('a', 'c'), text('b', 3)));
run('indexOf', () => call('indexOf', text('a', 'c'), text('b', 3)));
run('lastIndexOf', () => call('lastIndexOf', text('a', 'c'), text('b', 3)));
run('padStart', () => call('padStart', text('n', 9), text('a', '-')));
run('padEnd corto', () => call('padEnd', text('n', 2), text('a', '-')));
run('repeat', () => call('repeat', text('n', 2)));
run('replace', () => call('replace', text('a', 'c'), text('b', '[$&$`]')));
run('replaceAll', () => call('replaceAll', text('a', 'c'), () => { log.push('función'); return 1; }));
run('slice', () => call('slice', text('a', 1), text('b', -1)));
run('split', () => call('split', text('a', 'b'), text('n', 2)));
run('split con 0', () => call('split', text('a', 'b'), text('n', 0)));
run('split sin separador', () => call('split', undefined, text('n', 1)));
run('startsWith', () => call('startsWith', text('a', 'b'), text('i', 1)));
run('substring', () => call('substring', text('a', 4), text('b', 1)));
run('substr', () => call('substr', text('a', -4), text('b', 2)));
run('trim', () => call('trim'));
run('toUpperCase', () => call('toUpperCase'));
run('anchor', () => call('anchor', text('a', '"')));
run('raw', () => String.raw({ raw: text('r', 'abc') }, 1));
run('raw con longitud', () => String.raw({
  raw: { length: text('n', 3), 0: text('0', 'a'), 1: text('1', 'b'), 2: text('2', 'c') },
}, text('x', 1), text('y', 2), text('z', 3)));
run('fromCharCode', () => String.fromCharCode(text('a', 65), text('b', 65.9), text('c', 65536 + 66)));
run('fromCodePoint', () => String.fromCodePoint(text('a', 65), text('b', 0x1f600)));
run('fromCodePoint mal', () => String.fromCodePoint(text('a', 65), text('b', 1.5), text('c', 1)));
run('repeat mal', () => call('repeat', text('n', -1)));

// Símbolos, null y undefined.
for (const bad of [null, undefined, Symbol('s')]) {
  run('trim de ' + String(bad), () => String.prototype.trim.call(bad));
  run('indexOf de ' + String(bad), () => 'null undefined'.indexOf(bad));
  run('concat de ' + String(bad), () => 'x'.concat(bad));
  run('includes de ' + String(bad), () => ''.includes.call('undefined', bad));
}
run('split delega', () => 'a-b'.split({
  [Symbol.split](subject, limit) { return [subject, limit, this.x]; },
  x: 1,
}, 5));
run('replace delega', () => 'a-b'.replace({ [Symbol.replace]: (...args) => args }, 'con'));
run('match delega', () => 'a-b'.match({ [Symbol.match]: (...args) => args }));
run('search delega', () => 'a-b'.search({ [Symbol.search]: (...args) => args }));
run('matchAll delega', () => 'a-b'.matchAll({ [Symbol.matchAll]: (...args) => args }));
run('delega aunque this no sea un texto', () => String.prototype.split.call(5, {
  [Symbol.split]: subject => typeof subject,
}));
run('un número no delega', () => {
  Number.prototype[Symbol.split] = () => 'no';
  try { return '1525'.split(5); } finally { delete Number.prototype[Symbol.split]; }
});
run('startsWith con Symbol.match', () => 'a/x/'.startsWith({ [Symbol.match]: false, toString: () => 'a/' }));
run('startsWith con una expresión regular fingida', () => 'x'.startsWith({ [Symbol.match]: true }));
run('includes con una expresión regular fingida', () => 'x'.includes({ [Symbol.match]: 1 }));
