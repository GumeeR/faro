// Programas generados que llevan al límite al analizador, al compilador y a los registros.
const run = (name, source) => {
  try { console.log(name, (0, eval)(source)); } catch (e) {
    console.log(name, '!', e.name, String(e.message ?? e).slice(0, 60));
  }
};
const list = (n, f, sep = ',') => Array.from({ length: n }, (_, i) => f(i)).join(sep);
run('suma larga', list(3000, i => i, '+'));
run('suma de textos', list(3000, i => `'${i % 10}'`, '+') + '.length');
run('coma larga', '(' + list(5000, i => i) + ')');
run('array literal', `[${list(20000, i => i)}].length`);
run('objeto literal', `Object.keys({${list(5000, i => `k${i}:${i}`)}}).length`);
run('muchas variables', `(() => { ${list(3000, i => `let v${i} = ${i};`, '')} return v0 + v1500 + v2999; })()`);
run('variables capturadas', `(() => { ${list(2000, i => `let v${i} = ${i};`, '')} return () => v0 + v1999; })()()`);
run('muchos parámetros', `((${list(1000, i => 'p' + i)}) => p0 + p999)(${list(1000, i => i)})`);
run('muchos argumentos', `Math.max(${list(5000, i => i)})`);
run('switch', `((x) => { switch (x) { ${list(2000, i => `case ${i}: return ${i * 2};`, '')} } })(1999)`);
run('if anidados', `((x) => { ${'if (x) { '.repeat(300)} return 'dentro'; ${'}'.repeat(300)} })(1)`);
run('else if', `((x) => { ${list(1000, i => `if (x === ${i}) return ${i};`, ' else ')} })(999)`);
run(
  'bucles anidados',
  `(() => { let n = 0; ${list(30, i => `for (let i${i} = 0; i${i} < 1; i${i}++) {`, '')} n++; ${'}'.repeat(30)} return n; })()`,
);
run('funciones anidadas', '(() => '.repeat(200) + '7' + ')'.repeat(200) + '()'.repeat(200));
run('paréntesis', '('.repeat(500) + '1' + ')'.repeat(500));
run('arrays anidados', `${'['.repeat(500)}${']'.repeat(500)}.length`);
run('objetos anidados', `Object.keys(${'({a:'.repeat(300)}1${'})'.repeat(300)}).length`);
run('ternarios', list(500, i => `false ? ${i} : `, '') + "'fin'");
run('llamadas encadenadas', `[1]${'.concat(1)'.repeat(1000)}.length`);
run('accesos', `(o => { o.a = o; return o${'.a'.repeat(2000)} === o; })({})`);
run('opcionales', `(o => { o.a = o; return o${'?.a'.repeat(2000)} === o; })({})`);
run('unarios', '- '.repeat(1000) + '1');
run('typeof', 'typeof '.repeat(500) + '1');
run('lógicos', list(3000, () => '1', '&&'));
run('nullish', list(3000, () => 'null', '??') + '??"n"');
run('potencias', list(200, () => '1', '**'));
run('plantilla', '`' + '${1}'.repeat(3000) + '`.length');
run('try anidados', `(() => { ${'try {'.repeat(200)} throw 1; ${'} catch (e) { throw e + 1; }'.repeat(200)} })()`);
run(
  'finally anidados',
  `(() => { let n = 0; ${'try {'.repeat(100)} ${'} finally { n++; }'.repeat(100)} return n; })()`,
);
run('etiquetas', list(200, i => `l${i}:`, '') + '{ break l0; } 5');
run('comentarios', '/* x */'.repeat(5000) + '1');
run('líneas', '\n'.repeat(100000) + 'null.x');
run('identificador largo', `var ${'a'.repeat(50000)} = 5; ${'a'.repeat(50000)}`);
run('texto largo', `'${'x'.repeat(200000)}'.length`);
run(
  'clase grande',
  `(() => { class C { ${list(1000, i => `m${i}() { return ${i}; } static s${i} = ${i}; #p${i} = ${i};`, '')} g() { return this.#p999; } } return new C().g() + C.s500 + new C().m7(); })()`,
);
run('desestructuración grande', `(() => { const { ${list(500, i => `k${i} = ${i}`)} } = {}; return k499; })()`);
run(
  'patrón anidado',
  `(() => { const ${'['.repeat(200)}x${']'.repeat(200)} = ${'['.repeat(200)}9${']'.repeat(200)}; return x; })()`,
);
run('números', `[${list(1000, i => i + 0.5)}].reduce((a, b) => a + b)`);
run('textos distintos', `new Set([${list(5000, i => `'t${i}'`)}]).size`);
run('propagaciones', `[${list(1000, i => `...[${i}]`)}].length`);
run('generador con muchos yield', `[...(function* () { ${list(1000, i => `yield ${i};`, '')} })()].length`);
run('cadena de promesas', `typeof Promise.resolve()${'.then(x => x)'.repeat(500)}`);
