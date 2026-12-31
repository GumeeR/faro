prueba('un escape vale en cualquier lugar del nombre', () => {
  var \u0061bc = 1, a\u{62}d = 2, \u{000078} = 3;
  log(abc, abd, x);
  log({ \u0066oo: 1 }.foo, { f\u006fo: 2 }['foo']);
});
prueba('no convierte en válido lo que no lo es', () => {
  for (const s of ['var \\u0031a', 'var a\\u0020b', 'var \\u002d', 'var \\x61', 'var \\u{110000}', 'var \\u00', 'var a\\', 'var \\u200d']) log(s, lanza(() => eval(s)));
});
prueba('una palabra clave no puede llevar escapes', () => {
  for (const s of ['v\\u0061r a', 'typ\\u0065of 1', 'n\\u0065w Date', 'if (1) {} els\\u0065 {}', 'tr\\u0075e', 'n\\u0075ll', 'th\\u0069s', 'var v\\u0061r'])
    log(s, lanza(() => eval(s)));
});
prueba('pero sí un nombre de propiedad', () => {
  const o = { cl\u0061ss: 1, \u0069f: 2 };
  log(o.class, o.i\u0066, Object.keys(o));
});
prueba('las contextuales con escapes dejan de ser especiales', () => {
  for (const s of ['l\\u0065t\na = 1', '({ g\\u0065t x() {} })', '({ g\\u0065t: 1 }).get', '(\\u0061sync () => 1)', 'var \\u0061sync = 2; async', 'for (var a o\\u0066 [1]);'])
    log(s, lanza(() => eval(s)));
});
