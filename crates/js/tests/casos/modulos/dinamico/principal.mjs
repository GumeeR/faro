const m = await import('./cargado.mjs');
console.log(m.valor, m.default, m === await import('./cargado.mjs'), Object.keys(m));
await import('./cargado.mjs').then(({ valor }) => console.log('then', valor));
for (const [name, f] of Object.entries({
  'no existe': () => import('./no-existe.mjs').catch(e => { throw new e.constructor('no se encuentra'); }),
  'sintaxis': () => import('./mal-escrito.mjs'),
  'lanza': () => import('./lanza.mjs'),
  'lanza otra vez': () => import('./lanza.mjs'),
  'especificador': () => import({ toString() { throw new Error('toString'); } }),
  'símbolo': () => import(Symbol('s')),
  'exportación que falta': () => import('./importa-mal.mjs'),
})) try { await f(); console.log(name, 'ok'); } catch (e) { console.log(name + ':', e.name, e.message); }
const name = 'cargado'; console.log((await import(`./${name}.mjs`)).valor);
console.log(
  typeof import.meta,
  typeof import.meta.url,
  import.meta.url.endsWith('principal.mjs'),
  Object.getPrototypeOf(import.meta),
  import.meta === import.meta,
);
console.log(
  await eval("import('./cargado.mjs')") === m,
  await new Function("return import('./cargado.mjs')")().then(() => 'desde Function', e => 'falla'),
);
const p = import('./lento.mjs');
console.log('mientras');
console.log((await p).listo);
const [a, b] = await Promise.all([import('./lento.mjs'), import('./cargado.mjs')]);
console.log(a.listo, b.valor);
