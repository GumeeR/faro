// Las variables que crea un `eval` directo en la función que lo llama.
const t = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', `${e.name}: ${e.message}`); }
};
t('var', () => (function () { eval('var a = 1'); return a; })());
t('var se puede borrar', () => (function () { eval('var a = 1'); return [delete a, typeof a].join(); })());
t('la declarada no', () => (function () { var a = 1; return [delete a, typeof a].join(); })());
t('función', () => (function () { eval('function f() { return 2; }'); return f(); })());
t('let se queda dentro', () => (function () { eval('let a = 1'); return typeof a; })());
t('tapa la de fuera', () => { var a = 'fuera'; return (function () { eval('var a = "dentro"'); return a; })() + a; });
t('condicional', () => {
  var x = 'fuera';
  const f = c => { if (c) eval('var x = "eval"'); return x; };
  return [f(true), f(false), f(true)].join();
});
t('closure que lo ve después', () => {
  var x = 1;
  return (function () { const g = () => x; const before = g(); eval('var x = 2'); return [before, g()].join(); })();
});
t('parámetro', () => (function (a) { eval('var a = 9'); return [a, arguments[0]].join(); })(1));
t('var sobre let', () => (function () { let a = 1; eval('var a = 2'); })());
t('var sobre let de un bloque', () => (function () { { let a = 1; { eval('var a = 2'); } } })());
t('var sobre let de fuera', () => { let a = 1; return (function () { eval('var a = 2'); return a; })() + a; });
t('var sobre catch', () => (function () { try { throw 1; } catch (e) { eval('var e = 2'); return e; } })());
t('var sobre catch con patrón', () => (function () { try { throw [1]; } catch ([e]) { eval('var e = 2'); } })());
t('función en bloque', () => (function () {
  eval('{ function inner() { return 1; } } inner');
  return typeof inner;
})());
t('función en if', () => (function () { eval('if (true) { function inner() {} }'); return typeof inner; })());
t('estricto', () => (function () { eval('"use strict"; var s = 1'); return typeof s; })());
t('dentro de estricto', () => (function () { 'use strict'; eval('var s = 1'); return typeof s; })());
t('estricto dentro no contagia', () => (function () {
  eval('"use strict"');
  undeclaredByEval = 5;
  return delete globalThis.undeclaredByEval;
})());
t('cambia una de fuera', () => { let n = 1; eval('n++; n += 10'); return n; });
t('tdz', () => { eval('early'); let early = 1; });
t('const', () => { const c = 1; eval('c = 2'); });
t('anidado', () => { let a = 1; return eval('let b = 2; eval("let c = 3; a + b + c")'); });
t('anidado que declara', () => (function () { eval('eval("var deep = 7")'); return deep; })());
t('en parámetros', () => (function (a = eval('var p = 5'), b = p) { return [typeof p, b].join(); })());
t('en parámetros no llega al cuerpo', () => (function (a = eval('var q = 5')) { var q; return q; })());
t('en flecha con parámetros', () => ((a = eval('var z = 1; z')) => a)());
t('arguments en parámetros', () => ((a = eval('var arguments = 1')) => a)());
t('en función con parámetro arguments', () => (function (a = eval('var arguments = 1')) { return a; })());
t('en bucle', () => {
  const fs = [];
  for (let i = 0; i < 3; i++) fs.push(eval('() => i'));
  return fs.map(f => f()).join();
});
t('crea clausuras', () => (function () {
  let n = 0;
  const o = eval('({ inc: () => ++n, get: () => n })');
  o.inc();
  o.inc();
  return [n, o.get()].join();
})());
t('clase', () => { const C = eval('(class { #x = 5; get x() { return this.#x; } })'); return new C().x; });
t('nombre privado', () => { class C { #x = 6; m() { return eval('this.#x'); } } return new C().m(); });
t('nombre privado que no hay', () => { class C { #x = 6; m() { return eval('this.#y'); } } return new C().m(); });
t('with', () => {
  const o = { v: 1 };
  return new Function(
    'o',
    'with (o) { eval("var v = 2; var nueva = 3"); return [o.v, typeof o.nueva, nueva].join(); }',
  )(o);
});
t('generador', () => [...(function* () { yield eval('1'); eval('var g = 2'); yield g; })()].join());
t('typeof', () => (function () {
  const before = typeof late;
  eval('var late = 1');
  return [before, typeof late].join();
})());
t('llamar a lo que declara', () => (function () {
  eval('function hi() { return this === undefined || this === globalThis; }');
  return hi();
})());
t('100 veces', () => (function () { let s = 0; for (let i = 0; i < 100; i++) s += eval('i * 2'); return s; })());
t('this', () => (function () { return eval('this.v'); }).call({ v: 'mío' }));
t('flecha', () => (function () { return eval('() => this.v')(); }).call({ v: 'mío' }));
t('home', () => {
  class A { static who() { return 'A'; } }
  class B extends A { static who() { return eval('() => super.who()')() + 'B'; } }
  return B.who();
});
t('getter', () => { const o = { get x() { return eval('this.y'); }, y: 3 }; return o.x; });
t('redefine undefined', () => (function () { eval('var undefined = 5'); return undefined; })());
t('función con el mismo nombre que un parámetro', () => (function (a) {
  eval('function a() { return "f"; }');
  return typeof a;
})(1));
t('nombre de función con nombre', () => (function me() { eval('var me = 1'); return typeof me; })());
