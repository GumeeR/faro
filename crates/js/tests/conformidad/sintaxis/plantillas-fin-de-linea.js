// \r\n y \r se convierten en \n tanto en el valor como en raw; escapados, cuentan como continuación de línea.
prueba('normalización', () => {
  log(eval('`a\r\nb`').length, eval('`a\rb`').charCodeAt(1), eval('`a\n\rb`').length, eval('((s) => s.raw[0])`a\r\nb`') === 'a\nb');
});
prueba('continuación dentro de la plantilla', () => {
  log(eval('`a\\\r\nb`'), eval('((s) => s.raw[0])`a\\\r\nb`').length, `x\
y`);
});
prueba('U+2028 se queda como está', () => {
  log(eval('`\u2028`').charCodeAt(0).toString(16), eval('`\\\u2028`').length);
});
prueba('la sangría forma parte del texto', () => {
  const text = `
    uno
      dos
  `;
  log(text.split('\n').map((l) => l.length));
});
