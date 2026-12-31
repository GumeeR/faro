prueba('let como identificador fuera del modo estricto', () => {
  log(eval('var let = 1; let'), eval('var let = 2; let + 1'), eval('let = 5; let'), eval('var let = { x: 3 }; let.x'), eval('var let = (a) => a; let(4)'));
});
prueba('let seguido de [ siempre declara', () => {
  log(lanza(() => eval('var let = [1]; let[0]')), eval('let [a] = [7]; a'));
});
prueba('let y un salto de línea', () => {
  log(eval('let\nx1 = 6; x1'), lanza(() => eval('if (0) let\n{}')), lanza(() => eval('if (0) let\nx')), lanza(() => eval('do let\nx; while (0)')));
});
prueba('no se puede llamar let a lo que se declara con let, const o class', () => {
  for (const s of ['let let = 1', 'const let = 1', 'let [let] = [1]', 'class let {}', 'var let', 'function let() {}', 'for (let let of []);', 'for (let of []);', 'for (let of = 0; 0;);', 'for (let in {});'])
    log(s, lanza(() => typeof eval(s)));
});
prueba('en modo estricto está reservada', () => {
  for (const s of ['var let', 'let', 'let.x', '({ let: 1 }).let']) log(s, lanza(() => eval('"use strict"; ' + s)));
});
prueba('una declaración no puede ser el cuerpo de un if o un bucle', () => {
  for (const s of ['if (1) let x', 'if (1) const x = 1', 'while (0) let x', 'for (;0;) class A {}', 'if (1) class A {}', 'a: let x', 'a: { let x }']) log(s, lanza(() => eval(s)));
});
