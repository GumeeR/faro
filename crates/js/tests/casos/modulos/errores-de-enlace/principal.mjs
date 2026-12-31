const files = [
  'falta.mjs', 'ambigua.mjs', 'ciclo-de-estrellas.mjs', 'duplicada.mjs', 'sin-declarar.mjs', 'indirecta.mjs',
  'por-defecto.mjs', 'arguments.mjs', 'with.mjs', 'await-id.mjs', 'import-dentro.mjs', 'repetido.mjs', 'octal.mjs',
  'borra.mjs',
];
for (const f of files) await import('./' + f).then(
  () => console.log(f, 'ok'),
  e => console.log(f + ':', e.name, e.message),
);
