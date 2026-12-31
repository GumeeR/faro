// Un comentario con un salto dentro equivale a un salto; uno sin salto, a un espacio.
prueba('la inserción automática lo tiene en cuenta', () => {
  log(eval('1 /*\n*/ 2'), lanza(() => eval('1 /* */ 2')), eval('var q = 1; q /*\u2028*/ ++\nq'));
});
prueba('// termina en cualquiera de los cuatro saltos', () => {
  log(eval('// a\n1'), eval('// a\r2'), eval('// a\u20283'), eval('// a\u20294'), eval('// a\u00855'));
});
prueba('no se anidan', () => {
  log(lanza(() => eval('/* /* */ */ 1')), eval('/* // */ 2'), eval('// /*\n3'), eval('/**/4'), eval('/***/5'), lanza(() => eval('/* sin cerrar')));
});
prueba('separan palabras', () => {
  log(eval('var/**/v1=1;v1'), eval('typeof/**/1'), lanza(() => eval('va/**/r v2')));
});
