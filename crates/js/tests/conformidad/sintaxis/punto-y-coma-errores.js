// Donde no se inserta: en la misma línea, en la cabecera del for y cuando daría una sentencia vacía.
prueba('fragmentos incorrectos y sus vecinos correctos', () => {
  for (const s of [
    '{ 1 2 } 3', '{ 1\n2 } 3',
    'for (a; b\n)', 'for (var a = 0; false;\n);',
    'if (1)\nelse 2', 'if (1);\nelse 2',
    'var a b', 'var a\nb = 1',
    'a = b + c d', 'while (0)\n', 'while (0)\n;',
    'do 1 while (0)', 'do 1\nwhile (0)', 'do {} while (0) 1',
    'x\n=> 1', '(x)\n=> 1', '(x) =>\n1',
  ]) log(JSON.stringify(s), lanza(() => typeof Function(s)));
});
