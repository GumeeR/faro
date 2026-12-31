// import() del mismo módulo muchas veces: se evalúa una y todos reciben el mismo espacio de nombres (o el mismo error).
const all = await Promise.all(Array.from({ length: 5 }, () => import('./cuenta.mjs')));
console.log(new Set(all).size, evaluations, all[0].count, all[1].increase(), all[2].count, all[3].default);
const results = await Promise.allSettled([import('./falla.mjs'), import('./falla.mjs')]);
const late = await import('./falla.mjs').catch(e => e);
console.log(
  results.map(r => r.status),
  results[0].reason === results[1].reason,
  late === results[0].reason,
  String(late),
  failures,
);

// Quien lo pide antes de que termine también espera.
const order = [];
const first = import('./cuenta.mjs').then(() => order.push('primero'));
const second = import('./cuenta.mjs').then(() => order.push('segundo'));
order.push('síncrono');
await Promise.all([first, second]);
console.log(order);

// Se puede usar desde cualquier sitio, y el argumento es una expresión cualquiera que se convierte en texto.
const name = { toString() { order.push('toString'); return './cuenta.mjs'; } };
console.log((await import(name)).count, order.at(-1));
console.log((await eval('import("./cuenta.mjs")')).default, typeof import('./cuenta.mjs').then);
for (const bad of [Symbol('s'), { toString() { throw new Error('desde toString'); } }]) {
  console.log(await import(bad).then(() => 'bien', e => e.name + ': ' + e.message));
}
console.log(await import('./no-existe.mjs').then(() => 'bien', e => e.name));
console.log(
  await import('./cuenta.mjs', undefined).then(ns => ns.default),
  await import('./cuenta.mjs', {}).then(ns => ns.default),
);
for (const options of [5, null, { with: 5 }, { with: { type: 5 } }]) {
  console.log(await import('./cuenta.mjs', options).then(() => 'bien', e => e.name + ': ' + e.message));
}
