const o = { x: 5, f: () => ({}) }, noCallable = { [Symbol.asyncIterator]: 5 }; const n = 5, nul = null; let u;
const attempt = async (name, f) => {
  try { await f(); console.log(name, 'ok'); } catch (e) { console.log(name + ':', e.name, e.message); }
};
(async () => {
  await attempt('identificador', () => { for (const x of n); });
  await attempt('literal', () => { for (const x of 5); });
  await attempt('null', () => { for (const x of nul); });
  await attempt('undefined', () => { for (const x of u); });
  await attempt('miembro', () => { for (const x of o.x); });
  await attempt('llamada', () => { for (const x of o.f()); });
  await attempt('objeto', () => { for (const x of {}); });
  await attempt('propagado en array', () => [...n]);
  await attempt('propagado al final', () => Math.max(...n));
  await attempt('propagado en medio', () => Math.max(...n, 1));
  await attempt('patrón', () => { const [a] = n; });
  await attempt('patrón con null', () => { const [a] = nul; });
  await attempt('patrón en parámetro', () => (([a]) => a)(5));
  await attempt('yield* número', () => { (function* () { yield* n; })().next(); });
  await attempt('yield* null', () => { (function* () { yield* nul; })().next(); });
  await attempt('yield* undefined', () => { (function* () { yield* u; })().next(); });
  await attempt('yield* objeto', () => { (function* () { yield* {}; })().next(); });
  await attempt('for await número', async () => { for await (const x of n); });
  await attempt('for await null', async () => { for await (const x of nul); });
  await attempt('for await undefined', async () => { for await (const x of u); });
  await attempt('for await miembro', async () => { for await (const x of o.x); });
  await attempt('for await llamada', async () => { for await (const x of o.f()); });
  await attempt('for await objeto', async () => { for await (const x of {}); });
  await attempt('asyncIterator no función', async () => { for await (const x of noCallable); });
  await attempt('asyncIterator da un número', async () => {
    for await (const x of { [Symbol.asyncIterator]: () => 5 });
  });
  await attempt('yield* asíncrono null', async () => { await (async function* () { yield* nul; })().next(); });
  await attempt('fromAsync null', () => Array.fromAsync(null));
  await attempt('fromAsync no función', () => Array.fromAsync({ [Symbol.asyncIterator]: 5 }));
  await attempt('fromAsync síncrono no función', () => Array.fromAsync({ [Symbol.iterator]: 5 }));
  await attempt('new Map', () => new Map(5));
  await attempt('new Map con pares malos', () => new Map([1]));
  await attempt('new Set', () => new Set(5));
  await attempt('new Set iterador malo', () => new Set({ [Symbol.iterator]: () => 5 }));
  await attempt('Promise.all', () => Promise.all(5));
  await attempt('Object.fromEntries', () => Object.fromEntries(5));
  await attempt('Array.from', () => Array.from({ [Symbol.iterator]: 5 }));
  await attempt('Iterator.from', () => Iterator.from(5));
  await attempt('yield como fuente', () => {
    const it = (function* () { const [a] = yield; })();
    it.next();
    it.next();
  });
  await attempt('await como fuente', async () => { const [a] = await 5; });
})();
