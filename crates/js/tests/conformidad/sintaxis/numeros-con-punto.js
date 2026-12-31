prueba('un punto detrás de un entero es decimal', () => {
  log(5., .5, 5.e1, .5e1, 1..toString(), 1.0.toFixed(1), 1.5.toFixed(0), 1 .toFixed(2), (1).toFixed(1));
});
prueba('1.toFixed() es error', () => {
  for (const s of ['1.toFixed()', '1.e3', '1.e', '1e', '1e+', '1.5.5', '1..2', '..5', '.', '1.a'])
    log(s, lanza(() => (0, eval)(s)));
});
prueba('nada puede ir pegado detrás de un número', () => {
  for (const s of ['3in []', '3 in []', '3instanceof Object', '3a', '0b1a', '1n2', '1.0n', '3$', '3\\u0061', '3.in']) log(s, lanza(() => (0, eval)(s)));
});
prueba('acceso con corchetes', () => {
  log(1[0], 1['toString'](), 255['toString'](16));
});
