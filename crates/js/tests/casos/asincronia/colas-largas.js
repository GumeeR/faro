let n = 0;
let p = Promise.resolve();
for (let i = 0; i < 5000; i++) p = p.then(() => { n++; });
p.then(() => console.log('cadena', n));
(async () => {
  let t = 0;
  const rec = async d => { if (d === 0) return 0; return 1 + await rec(d - 1); };
  console.log('recursión', await rec(500));
  const step = async () => { if (t++ < 2000) return step(); return t; };
  console.log('encadenadas', await step());
  class Queue {
    #items = [];
    #waiting = [];
    push(x) { const w = this.#waiting.shift(); w ? w(x) : this.#items.push(x); }
    async pop() { return this.#items.length ? this.#items.shift() : new Promise(r => this.#waiting.push(r)); }
  }
  const q = new Queue(), got = [];
  const consumer = async id => { for (; ;) { const x = await q.pop(); if (x === null) return; got.push(id + x); } };
  const cs = [consumer('a'), consumer('b')];
  for (let i = 0; i < 6; i++) { q.push(i); await null; }
  q.push(null);
  q.push(null);
  await Promise.all(cs);
  console.log(got.join());
  const mutex = () => { let last = Promise.resolve(); return f => last = last.then(f, f); };
  const lock = mutex(), order = [];
  await Promise.all([3, 1, 2].map(k => lock(async () => {
    order.push('<' + k);
    for (let i = 0; i < k; i++) await null;
    order.push(k + '>');
  })));
  console.log(order.join(''));
  const pool = async (tasks, size) => {
    const out = [];
    let i = 0, active = 0, max = 0;
    await Promise.all(Array.from({ length: size }, async () => {
      while (i < tasks.length) {
        const k = i++;
        active++;
        max = Math.max(max, active);
        out[k] = await tasks[k]();
        active--;
      }
    }));
    return [out, max];
  };
  console.log(await pool([1, 2, 3, 4, 5].map(x => async () => { await null; return x * x; }), 2));
  const retry = async (f, n) => {
    for (let i = 1; ; i++) try { return await f(i); } catch (e) {
      if (i === n) throw e;
      console.log('reintento', i, e);
    }
  };
  console.log(await retry(async i => { if (i < 3) throw 'fallo ' + i; return 'logrado'; }, 5));
  await retry(async () => { throw 'siempre'; }, 2).catch(e => console.log(e));
})();
