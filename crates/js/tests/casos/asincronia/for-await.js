(async () => {
  const seen = [];
  for await (const x of [Promise.resolve(1), 2, (async () => 3)()]) seen.push(x);
  console.log(seen);
  const syncIt = {
    i: 0,
    [Symbol.iterator]() { return this; },
    next() { return { value: this.i, done: this.i++ > 2 }; },
    return() { console.log('return síncrono'); return {}; },
  };
  for await (const x of syncIt) if (x === 1) break;
  const rejecting = {
    [Symbol.iterator]() {
      let i = 0;
      return {
        next: () => ({ value: i++ ? Promise.reject('valor rechazado') : 'ok', done: false }),
        return() { console.log('cierra'); return {}; },
      };
    },
  };
  try { for await (const x of rejecting) console.log(x); } catch (e) { console.log(e); }
  for (const [n, v] of Object.entries({
    número: 5,
    null: null,
    objeto: {},
    'asyncIterator malo': { [Symbol.asyncIterator]: 5 },
    'no da objeto': { [Symbol.asyncIterator]: () => 5 },
    'next malo': { [Symbol.asyncIterator]: () => ({}) },
    'resultado malo': { [Symbol.asyncIterator]: () => ({ next: () => 5 }) },
    'resultado rechazado': { [Symbol.asyncIterator]: () => ({ next: () => Promise.reject('rn') }) },
    'asyncIterator null': { [Symbol.asyncIterator]: null, *[Symbol.iterator]() { yield 'del síncrono'; } },
  })) try { for await (const x of v) console.log(n, x); } catch (e) { console.log(n + ':', e?.message ?? e); }
  const ai = {
    [Symbol.asyncIterator]() {
      return {
        next: async () => ({ value: 'v', done: false }),
        async return() { console.log('return asíncrono'); return {}; },
      };
    },
  };
  for await (const x of ai) break;
  a: for (const i of [1, 2]) for await (const x of ai) { continue a; }
  const bad = {
    [Symbol.asyncIterator]() {
      return { next: async () => ({ value: 'v', done: false }), async return() { return 5; } };
    },
  };
  try { for await (const x of bad) break; } catch (e) { console.log(e.name, e.message); }
  try { for await (const x of bad) throw 'cuerpo'; } catch (e) { console.log(e); }
  const fns = [];
  for await (const x of [1, 2]) fns.push(() => x);
  console.log(fns.map(f => f()));
  for await (const { a, b: [c] } of [{ a: 1, b: [2] }]) console.log(a, c);
  let ext;
  for await (ext of ['e']);
  console.log(ext);
  const o = {};
  for await (o.p of ['p']);
  console.log(o);
  for await (var hoisted of [1]);
  console.log(hoisted);
  for await (const async of ['async']) console.log(async);
  const log = [];
  const interleave = async (n, k) => { for await (const x of Array(k).fill(n)) log.push(x); };
  await Promise.all([interleave('a', 3), interleave('b', 3)]);
  console.log(log.join(''));
})();
