// A qué línea y columna señala la traza de cada error.
const where = (source, strict) => {
  try {
    new Function(strict ? `"use strict"; ${source}` : source)();
    return 'no falla';
  } catch (e) {
    const line = e.stack.split('\n').find(line => line.includes('<anonymous>:'));
    const [row, column] = line.slice(line.lastIndexOf('<anonymous>:') + 12).replace(')', '').split(':');
    return `${row - 2}:${column - (strict ? 14 : 0)} ${e.message}`;
  }
};
const show = (title, sources, strict = false) => {
  console.log(`-- ${title}`);
  for (const source of sources) console.log(source.padEnd(50), where(source, strict));
};
show('Lo primero de una sentencia señala a su comienzo; lo demás, a sí mismo.', [
  'return t;', 'throw t;', 'if (t) 1;', 'while (t) 1;', 'do 1; while (t);', 'for (;t;) 1;', 'for (t;;) break;', 'for (;;t) continue;',
  'switch (t) { }', 'switch (1) { case t: }', 'var a = t;', 'let a = t;', 'const a = t;', 'let b, a = t;', 'let a; a = t;', 't;',
]);
show('Dentro de cada construcción, y en la zona muerta.', [
  'while (-t) 1;', 'do 1; while (-t);', 'for (;-t;) 1;', 'for (-t;;) break;', 'for (;;-t) continue;', 'switch (1) { case -t: }',
  'switch (-t) { }', 'var a = -t;', 'let b, a = -t;', 'for (const x of -t) 1;', 'for (const x in -t) 1;', 'for (let i = -t;;) break;',
  'class A { static x = -t }', 'class A { x = -t } new A();', 'class A extends (-t) { }', 'class A { [-t] = 1 }', '(() => -t)();',
  'let f = (a = -t) => 1; f();', 'let { a = -t } = {};',
]);
show('Lo que se llama y lo que se cambia no tienen posición propia.', [
  'f(t); function f() {}', 'f(t = t); function f() {}', 'let a; f(a = t); function f() {}', 'let a; f(1, a = t); function f() {}',
  'f(1, t = t); function f() {}', 'f(1 + (t = t)); function f() {}', 'let o = {}; f(o.x = t); function f() {}',
  'let o = {}; o.y = o.x = t;', 'let a, b; a = b = t;', 'let a, b; a = 1 + (b = t);', 'let a; f(1, t()); function f() {}',
]);
show('Escribir, borrar y operar.', [

], true);
