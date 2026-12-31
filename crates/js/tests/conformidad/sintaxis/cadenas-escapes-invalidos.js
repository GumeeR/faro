prueba('escapes incompletos o fuera de rango', () => {
  for (const s of ['"\\x"', '"\\x4"', '"\\xg1"', '"\\u"', '"\\u004"', '"\\u{}"', '"\\u{110000}"', '"\\u{10FFFF}"', '"\\u{ 41}"', '"\\u{41"', '"\\u{4_1}"', '"\\u{0000000041}"'])
    log(s, lanza(() => eval(s).length));
});
prueba('cadenas sin cerrar', () => {
  for (const s of ['"abc', "'abc", '"abc\'', '"abc\\"', '`abc', '`${1', '`${1}']) log(s, lanza(() => eval(s)));
});
