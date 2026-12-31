// Cada valor se convierte a texto antes de evaluar la expresión siguiente (cambio de ES2015 que casi nadie recuerda).
prueba('evaluar y convertir, uno por uno', () => {
  const steps = [];
  const v = (n) => { steps.push('evalúa ' + n); return { toString() { steps.push('convierte ' + n); return n; } }; };
  log(`<${v('a')}-${v('b')}>`, steps);
});
prueba('si la primera conversión lanza, la segunda expresión no se evalúa', () => {
  const steps = [];
  try { `${{ toString() { throw new Error('basta'); } }}${steps.push('no llega')}`; } catch (e) { log(e, steps); }
});
prueba('en una etiqueta no se convierte nada', () => {
  const o = { toString() { throw new Error('no se llama'); } };
  log(((s, ...v) => v[0] === o)`a${o}b`);
});
