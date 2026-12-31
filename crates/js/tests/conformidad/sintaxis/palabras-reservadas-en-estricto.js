prueba('implements, interface, package y compañía', () => {
  for (const w of ['implements', 'interface', 'package', 'private', 'protected', 'public', 'static', 'let', 'yield'])
    log(w, lanza(() => eval(`var ${w} = 1; ${w}`)), lanza(() => eval(`"use strict"; var ${w} = 1`)), lanza(() => eval(`"use strict"; ({ ${w}: 2 }).${w}`)));
});
prueba('siempre reservadas', () => {
  for (const w of ['enum', 'class', 'const', 'export', 'extends', 'import', 'super', 'null', 'true', 'this', 'with', 'debugger']) log(w, lanza(() => eval(`var ${w}`)));
});
prueba('nunca reservadas', () => {
  for (const w of ['abstract', 'boolean', 'int', 'native', 'goto', 'as', 'from', 'target', 'meta', 'undefined_', 'accessor', 'using']) log(w, lanza(() => eval(`"use strict"; var ${w} = 1; ${w}`)));
});
prueba('eval y arguments no se pueden asignar ni declarar', () => {
  const run = eval; // indirecta: lo que declare va al ámbito global y no estropea este bucle
  for (const s of ['var eval', 'let arguments', 'eval = 1', 'arguments++', 'function eval() {}', 'function f(arguments) {}', '(eval) => 1', 'eval => 1', 'try {} catch (eval) {}', '({ eval } = {})', '[arguments] = []', '({ eval: 1 })', 'class eval {}', 'for (eval of []);'])
    log(s, lanza(() => typeof run(s)), lanza(() => typeof run('"use strict"; ' + s)));
  globalThis.eval = run;
});
