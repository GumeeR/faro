// Un salto de línea detrás de return, break y continue termina la sentencia; detrás de throw es un error.
prueba('return seguido de un salto devuelve undefined', () => {
  const f = () => {
    return
    { valor: 1 }
  };
  const g = () => { return ( // el paréntesis evita la inserción
    1
  ); };
  log(f(), g());
});
prueba('un comentario de varias líneas también cuenta como salto', () => {
  const f = () => { return /*
  */ 1; };
  const g = () => { return /* en la misma línea */ 1; };
  log(f(), g());
});
prueba('break y continue no toman la etiqueta de la línea siguiente', () => {
  const seen = [];
  outer: for (let i = 0; i < 3; i++) {
    for (let j = 0; j < 3; j++) {
      if (j === 1) break
      outer
      seen.push(i + '' + j);
    }
  }
  log(seen);
  function outer() {}
});
prueba('continue seguido de un salto afecta solo al bucle interior', () => {
  let n = 0;
  outer: for (let i = 0; i < 2; i++) for (let j = 0; j < 3; j++) {
    n++;
    if (j === 0) continue
    outer
    n += 10;
  }
  log(n);
  var outer;
});
prueba('throw no admite salto', () => {
  log(lanza(() => Function('throw\n1')), lanza(() => Function('throw 1')()));
});
