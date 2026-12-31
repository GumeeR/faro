prueba('la etiqueta recibe los trozos y los valores', () => {
  const tag = (s, ...v) => [s, s.raw, v];
  log(tag`a${1}b${2}`, tag``, tag`${0}`, tag`solo`);
});
prueba('raw conserva los escapes; cooked los interpreta', () => {
  const tag = (s) => [s[0].length, s.raw[0]];
  log(tag`\n`, tag`\u0041`, tag`\x41\\`, tag`\``, tag`\
`);
});
prueba('String.raw', () => {
  log(String.raw`C:\nuevo\x${1 + 1}`, String.raw`\``, String.raw({ raw: 'abc' }, 1, 2, 3), String.raw({ raw: ['x', 'y', 'z'] }, 0), String.raw({ raw: [] }, 1));
});
prueba('los dos arrays están congelados y raw no es enumerable', () => {
  const s = ((x) => x)`a${1}b`;
  log(Object.isFrozen(s), Object.isFrozen(s.raw), Array.isArray(s.raw), Object.keys(s), Object.getOwnPropertyDescriptor(s, 'raw').enumerable);
});
prueba('el this de una etiqueta que es miembro', () => {
  const o = { name: 'obj', tag(s) { return this.name + ':' + s[0]; } };
  log(o.tag`x`, o['tag']`y`);
});
prueba('una etiqueta que devuelve otra función', () => {
  const twice = (a) => (b) => a[0] + b[0];
  log(twice`uno``dos`);
});
prueba('new abarca la etiqueta: construye lo que ella devuelve', () => {
  const makeClass = (s) => function (x) { this.arg = s[0] + x; };
  log(new makeClass`a`(1).arg, new makeClass`b`().arg, lanza(() => new makeClass`c`.arg));
});
