// En una etiqueta, un escape mal escrito da undefined en lugar de un error (ES2018); sin etiqueta sigue siendo un error.
prueba('con etiqueta', () => {
  const tag = (s, ...v) => [s[0], s.raw[0], s.length];
  log(tag`\unicode`, tag`\xerxes`, tag`\u{110000}`, tag`\01`, tag`\u{`, tag`\9`);
});
prueba('solo se estropea el trozo que lo tiene', () => {
  log(((s) => [...s])`a${1}\u${2}c`);
});
prueba('sin etiqueta', () => {
  for (const s of ['`\\unicode`', '`\\xg`', '`\\01`', '`\\0`', '`\\1`', '`\\8`', '`a${1}\\u`', '`\\u{41}`']) log(s, lanza(() => eval(s)));
});
