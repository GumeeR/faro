// `a` salto `++` `b` es `a; ++b`: el operador posfijo no puede ir en otra línea.
prueba('++ en su propia línea se aplica a lo siguiente', () => {
  let a = 1, b = 1
  a
  ++
  b
  log(a, b);
});
prueba('-- en su propia línea', () => {
  let a = 1, b = 1
  a
  --b
  log(a, b);
});
prueba('i + + + j, i++ + j', () => {
  let i = 1, j = 2;
  log(i + + + j, i, i++ + j, i, i + ++j, j);
});
prueba('un salto dentro del prefijo no importa', () => {
  let c = 5;
  const r = ++
  c;
  log(r, c);
});
prueba('en una expresión que continúa, es error', () => {
  log(lanza(() => Function('let a = 1; return (a\n++)')), lanza(() => Function('let a = 1; return (a++\n)')()));
});
