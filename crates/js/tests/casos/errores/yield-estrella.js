// yield* con lo que no se puede recorrer.
const o = { x: 5, f: () => ({}) };
let n = 5, u, nul = null;
const G = {
  ident: function* () { yield* n; },
  lit: function* () { yield* 5; },
  nulo: function* () { yield* nul; },
  indef: function* () { yield* u; },
  miembro: function* () { yield* o.x; },
  llamada: function* () { yield* o.f(); },
  objeto: function* () { yield* {}; },
  malo: function* () { yield* { [Symbol.iterator]: 5 }; },
  malo2: function* () { yield* { [Symbol.iterator]: () => 5 }; },
};
for (const [k, g] of Object.entries(G)) try { g().next(); } catch (e) { console.log(k, e.message); }
const bad = { [Symbol.asyncIterator]: 5 }, bad2 = { [Symbol.asyncIterator]: () => 5 };
const bad3 = { [Symbol.asyncIterator]: null, [Symbol.iterator]: 5 };
(async () => {
  const A = {
    ident: async function* () { yield* n; },
    lit: async function* () { yield* 5; },
    nulo: async function* () { yield* nul; },
    indef: async function* () { yield* u; },
    miembro: async function* () { yield* o.x; },
    llamada: async function* () { yield* o.f(); },
    objeto: async function* () { yield* {}; },
    malo: async function* () { yield* { [Symbol.asyncIterator]: 5 }; },
    malo2: async function* () { yield* { [Symbol.asyncIterator]: () => 5 }; },
    malo3: async function* () { yield* { [Symbol.asyncIterator]: null, [Symbol.iterator]: 5 }; },
  };
  for (const [k, g] of Object.entries(A)) try { await g().next(); } catch (e) { console.log('async', k, e.message); }
  for (const [k, f] of Object.entries({
    ident: async () => { for await (const x of n); },
    lit: async () => { for await (const x of 5); },
    nulo: async () => { for await (const x of nul); },
    indef: async () => { for await (const x of u); },
    miembro: async () => { for await (const x of o.x); },
    llamada: async () => { for await (const x of o.f()); },
    llamada2: async () => { const f = o.f; for await (const x of f()); },
    objeto: async () => { for await (const x of {}); },
    malo: async () => { for await (const x of bad); },
    malo2: async () => { for await (const x of bad2); },
    malo3: async () => { for await (const x of bad3); },
  })) try { await f(); } catch (e) { console.log('for await', k, e.message); }
  if (Array.fromAsync) for (const v of [
    5, null, undefined, {}, { [Symbol.asyncIterator]: 5 }, { [Symbol.iterator]: 5 },
  ]) try { console.log(await Array.fromAsync(v)); } catch (e) { console.log('fromAsync', e.message); }
})();
