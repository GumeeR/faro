prueba('interpolación, varias líneas y anidadas', () => {
  const name = 'Faro', n = 3;
  log(`Hola, ${name}`, `${n}${n}`, `a
b`, `${`dentro ${`más ${n}`}`}`, ``.length, `$ {x} $${n} \${n} $`);
});
prueba('llaves, comillas y comentarios dentro de la interpolación', () => {
  log(`${{ a: 1 }.a}`, `${'}'}`, `${"`"}`, `${/* nada } */ 1}`, `${(() => { return '{' + 1 + '}'; })()}`, `${[1, [2, 3]]}`);
});
prueba('la conversión es ToString: usa toString antes que valueOf', () => {
  const o = { toString: () => 'texto', valueOf: () => 'valor' };
  log(`${o}`, '' + o, `${null} ${undefined} ${true} ${-0} ${[]} ${{}} ${10n}`);
});
prueba('un símbolo no se convierte', () => {
  try { `${Symbol('s')}`; } catch (e) { log(e); }
  log(`${String(Symbol('s'))}`);
});
prueba('expresiones con comas y asignaciones', () => {
  let x = 1;
  log(`${x = 5, x + 1}`, `${x++}${x++}`, x);
});
