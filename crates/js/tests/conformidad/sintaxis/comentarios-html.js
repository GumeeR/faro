// Anexo B: <!-- comenta hasta el final de la línea; --> también, pero solo si delante no hay código en su línea.
prueba('<!-- en cualquier sitio', () => {
  let x = 1; <!-- x = 2;
  log(x);
});
prueba('--> al principio de la línea', () => {
  let x = 1;
--> x = 2;
  /* un comentario delante no molesta */ --> x = 3;
  log(x);
});
prueba('--> detrás de código son dos operadores', () => {
  let x = 3, n = 0;
  while (x --> 0) n++;
  log(x, n);
});
prueba('dentro de una cadena o de una expresión regular no cuentan', () => {
  log('<!-- texto -->', /<!--/.test('<!--'), `-->`);
});
prueba('detrás de un comentario de varias líneas', () => {
  log(eval('var y = 1; /*\n*/--> y = 2;\ny'), eval('/* a */ /*\n*/ --> z\n5'), eval('--> nada\n6'));
});
prueba('x<!--y es x y un comentario', () => {
  let x = 5, y = 1;
  const r = x<!--y
  ;
  log(r, y);
});
prueba('en Function también valen, si acaban en salto', () => {
  log(Function('<!-- a\nreturn 1\n--> b')(), Function('a <!-- nota', 'return a')(3), Function('a\n--> nota', 'return a')(4));
  log(lanza(() => Function('--> nota', ''))); // delante, en la misma línea, queda `function anonymous(`
});
