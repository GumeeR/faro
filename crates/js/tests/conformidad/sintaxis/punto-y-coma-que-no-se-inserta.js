// Una línea que empieza por ( [ ` + - / . sigue la sentencia anterior.
prueba('paréntesis en la línea siguiente: es una llamada', () => {
  const f = (x) => 'llamada con ' + x;
  const a = f
  (1)
  log(a);
});
prueba('corchete en la línea siguiente: es un acceso', () => {
  const list = [10, 20, 30]
  const b = list
  [1, 2]
  log(b);
});
prueba('acento grave en la línea siguiente: es una plantilla etiquetada', () => {
  const tag = (s) => 'etiqueta ' + s.raw[0];
  const c = tag
  `hola`
  log(c);
});
prueba('signos en la línea siguiente: operación binaria', () => {
  const d = 5
  -2
  const e = 5
  +2
  log(d, e);
});
prueba('una barra en la línea siguiente divide', () => {
  const g = 2, i = 1
  const h = 12
  /g/i
  log(h);
});
prueba('el punto encadena aunque haya comentarios en medio', () => {
  const s = 'abc'
    // primero en mayúsculas
    .toUpperCase()
    /* y luego al revés */
    .split('').reverse().join('')
  log(s);
});
prueba('la función inmediata sin punto y coma delante llama a lo anterior', () => {
  let r = 'nada';
  try {
    const x = 1
    ;(function () { r = 'bien separada'; })()
    const y = 1
    (function () { r = 'no llega'; })()
  } catch (e) { log(e); }
  log(r);
});
