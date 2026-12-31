prueba('escapes de un carácter', () => {
  log(['\b', '\t', '\n', '\v', '\f', '\r', '\0', '\'', '\"', '\\'].map((c) => c.charCodeAt(0)));
});
prueba('hexadecimales y Unicode', () => {
  log('\x41', '\u0041', '\u{41}', '\u{1F600}'.length, '\u{000041}', '\uD83D\uDE00' === '\u{1F600}');
});
prueba('una barra delante de otro carácter no hace nada', () => {
  log('\a\c\d\q\z\/\-\$\{', '\ñ', '\8\9');
});
prueba('la barra al final de la línea la continúa', () => {
  log('uno \
dos', "con espacios \
    delante", eval('"a\\\r\nb"'), eval('"a\\\u2028b"'), eval('"a\\\rb"'));
});
prueba('U+2028 y U+2029 pueden ir sin escapar', () => {
  log(eval('"a\u2028b"').length, eval("'\u2029'").charCodeAt(0), lanza(() => eval('"a\nb"')), lanza(() => eval('"a\rb"')));
});
