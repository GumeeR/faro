prueba('identificador fuera de funciones asíncronas y módulos', () => {
  log(eval('var await = 1; await'), eval('(function await() { return 2 })()'), eval('var await = 3; await + 1'), eval('"use strict"; var await = 5; await'), eval('await: for (;;) break await; 6'));
});
prueba('dentro de una asíncrona es un operador', () => {
  for (const s of ['async function f() { var await }', 'async function f(await) {}', 'async function f() { await }', 'async function f() { await 1 }', 'async (await) => 1', 'async function f() { function g(await) {} }',
    'async function f() { () => { var await } }', 'async function await() {}', '(async function await() {})', 'function f() { await 1 }', 'async function f(a = await 1) {}', 'async (a = await 1) => 1'])
    log(s, lanza(() => typeof eval(s)));
});
prueba('en un bloque estático no puede usarse', () => {
  for (const s of ['class A { static { await } }', 'class A { static { var await } }', 'class A { static { (function await() {}) } }', 'class A { static { () => await } }', 'class A { static { ({ await: 1 }) } }'])
    log(s, lanza(() => typeof eval(s)));
});
prueba('es unario: -await x, await x ** 2', () => {
  for (const s of ['-await 1', 'await 1 ** 2', '(await 1) ** 2', 'await await 1', '!await 1', 'await\n1', 'await -1']) log(s, lanza(() => typeof Function(`return async () => ${s}`)));
});
