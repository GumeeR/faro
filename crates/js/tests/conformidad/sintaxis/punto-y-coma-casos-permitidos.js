prueba('detrás de do-while no hace falta, ni con salto', () => {
  let n = 0;
  do n++; while (n < 3) log('n vale', n);
  log(eval('do ; while (0) 7'));
});
prueba('antes de una llave de cierre y al final del texto', () => {
  const f = () => { const x = 1; { x } return x + 1 };
  log(f(), eval('var asiEnd = 3'), eval('asiEnd'));
});
prueba('entre sentencias en líneas distintas', () => {
  log(eval('1\n2\n3'), eval('1\r2'), eval('1\u20282'), eval('1\u20293'));
});
prueba('var sin valor y siguiente línea', () => {
  var a
  a = 1
  var b
  = 2
  log(a, b);
});
prueba('sentencias que terminan en función o clase', () => {
  function f() { return 'f' } class C { } log(f(), typeof C);
  const g = function () { return 'g' }
  log(g());
});
