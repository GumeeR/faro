prueba('identificador fuera de un generador', () => {
  log(eval('var yield = 1; yield'), eval('var yield = 2; yield * 3'), eval('(function yield() { return 4 })()'), eval('yield: for (;;) break yield; 5'));
});
prueba('no lo es en modo estricto ni dentro de un generador', () => {
  for (const s of ['"use strict"; var yield', 'function* g() { var yield }', 'function* g(yield) {}', 'function* g() { function yield() {} }', 'function* yield() {}', '(function* yield() {})', 'function* g() { (yield) => 1 }', 'function* g() { yield: 1 }'])
    log(s, lanza(() => typeof eval(s)));
});
prueba('dentro de una función normal anidada en un generador vuelve a serlo', () => {
  function* g() { yield (function () { var yield = 8; return yield; })(); }
  log(g().next());
});
prueba('su argumento acaba en el salto de línea', () => {
  function* g() {
    const a = yield
    1
    const b = yield /re/.source;
    yield [a, b];
  }
  const it = g();
  log(it.next(), it.next('A'), it.next('B'));
});
prueba('precedencia: abarca toda la asignación', () => {
  function* g() { const r = yield 1 + 1, s = (yield) + 1; return [r, s, (yield, 9)]; }
  const it = g();
  log(it.next(), it.next('x'), it.next(1), it.next());
  for (const s of ['1 + yield 2', 'yield + 1', 'yield ? 1 : 2', 'typeof yield', '[yield, yield]', '{ a: yield }', 'yield\n* 2'])
    log(s, lanza(() => typeof Function(`return function* () { ${s[0] === '{' ? '(' + s + ')' : s} }`)));
});
