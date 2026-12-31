const log = [];
async function f(x) { log.push('entra'); const y = await x; log.push('sigue'); return y * 2; }
f(Promise.resolve(4)).then(v => console.log(v, log));
log.push('fuera');
async function err() { throw new Error('asíncrono'); }
err().catch(e => console.log(e.message));
async function sync(a = (() => { throw new Error('parámetro'); })()) { }
sync().catch(e => console.log(e.message));
(async () => {
  try { await err(); } catch (e) { console.log('capturado', e.message); } finally { console.log('finally'); }
  const [a, b] = await Promise.all([1, 2].map(async x => { await null; return x * 10; }));
  console.log(a, b);
  console.log(await await 5, (await { x: 1 }).x, `${await 'tpl'}`, [await 1, await 2], {
    [await 'k']: await 'v',
  }, -await 5, !(await 0), await (async () => 'iife')(), typeof await 1);
  let t = 0;
  for (let i = 0; i < 1000; i++) t += await i;
  console.log(t);
  const o = {
    v: 7,
    async m() { return await this.v; },
    a: async function () { return this.v; },
    ar: async () => typeof this,
  };
  console.log(await o.m(), await o.a(), await o.ar());
  class K {
    #p = 1;
    async m() { return this.#p + await 1; }
    static async s() { return this.name; }
    async *g() { yield await this.m(); }
  }
  console.log(await new K().m(), await K.s());
  for await (const x of new K().g()) console.log(x);
  const seq = [];
  await Promise.all([1, 2, 3].map(async i => {
    seq.push('a' + i);
    await null;
    seq.push('b' + i);
    await null;
    seq.push('c' + i);
  }));
  console.log(seq.join());
  const r = await new Promise(res => res({ then(f) { f('desenvuelto'); } }));
  console.log(r);
  async function args() { await null; return arguments.length + arguments[0]; }
  console.log(await args(1, 2));
  if (await true) console.log('if');
  while (await false);
  switch (await 2) { case await 2: console.log('switch'); }
  const cond = (await 0) || (await 'or');
  console.log(cond, await null ?? 'nn');
  label: for (const i of [1, 2]) {
    for (const j of [1, 2]) { await null; if (j === 1) continue label; console.log('no'); }
  }
  const g = async (a, { b } = {}, ...c) => [a, b, c];
  console.log(await g(1, { b: 2 }, 3, 4), g.name, g.length);
  try {
    await (async () => { try { return await Promise.reject('r'); } finally { console.log('fin'); } })();
  } catch (e) { console.log('fuera', e); }
  console.log(await (async () => {
    try { return 'try'; } finally { await null; console.log('espera en finally'); }
  })());
  await null;
  try { null.x; } catch (e) { console.log(e.message); }
  throw 'final';
})().catch(e => console.log('termina', e));
console.log(f(1) instanceof Promise, Object.prototype.toString.call(f), f(1).constructor === Promise);
