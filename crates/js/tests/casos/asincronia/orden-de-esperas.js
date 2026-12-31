// `await` dentro de todo tipo de expresiones: lo que está a medias se conserva.
const id = async x => x; const log = (...a) => console.log(...a);
(async () => {
  log(await id(1) + await id(2) * await id(3));
  log([await id(1), ...await id([2, 3]), await id(4)]);
  log({ a: await id(1), [await id('b')]: await id(2), ...await id({ c: 3 }) });
  log(`${await id('x')}-${await id('y')}`);
  log((await id({ m(...a) { return this.v + a.join(); }, v: 'v' })).m(await id(1), await id(2)));
  log(
    await id(true) ? await id('sí') : await id('no'),
    await id(null) ?? await id('nulo'),
    await id(0) || await id('o'),
    await id(1) && await id('y'),
  );
  const o = { x: 1, arr: [1, 2] };
  o.x += await id(5);
  o.arr[await id(1)] = await id(9);
  o[await id('k')] ??= await id('nuevo');
  log(o);
  let x = 1;
  x = x + (await id((x = 10, 2)));
  log(x);
  const f = async (a, b = await_(a)) => [a, b];
  function await_(a) { return a + 1; }
  log(await f(1));
  log(typeof await id('t'), !await id(false), -await id(3), void await id(1), delete (await id(o)).k, o.k);
  const { a = await id('defecto'), ...rest } = await id({ b: 2, c: 3 });
  log(a, rest);
  const [p, , q = await id(8)] = await id([1, 2]);
  log(p, q);
  log(new (await id(Map))([[1, await id(2)]]).get(1));
  log(await (await id(async () => 'doble'))());
  for (let i = await id(0); i < await id(3); i += await id(1)) log('i', i);
  for (const k in await id({ u: 1, v: 2 })) log(k, await id(k));
  for (const v of await id([5, 6])) log(await id(v));
  let n = 3;
  while (await id(n--)) log('n', n);
  do { n += await id(2); } while (await id(n < 3));
  log(n);
  switch (await id(2)) {
    case await id(1): log('uno');
    case await id(2): log('dos');
    case 3: log('tres'); break;
    default: log('no');
  }
  try { throw await id('lanzado'); } catch (e) {
    log(e, await id('en catch'));
  } finally { log(await id('en finally')); }
  const r = await (async () => {
    try { return await id('return'); } finally { await id(0); log('antes de volver'); }
  })();
  log(r);
  lbl: for (const i of [1, 2]) for (const j of [1, 2]) { if (await id(j === 2)) continue lbl; log(i, j); }
  class C {
    static async s() { return await id('estático'); }
    async #p() { return await id('privado'); }
    async q() { return await this.#p(); }
    get g() { return id('get'); }
  }
  log(await C.s(), await new C().q(), await new C().g);
  class D extends C { async q() { return 'super ' + await super.q(); } }
  log(await new D().q());
  log(await id(async () => 1) instanceof Function, (await Promise.all([1, 2].map(async v => await id(v) * 2))).join());
  const args = async function () { return [arguments.length, await id(arguments[0]), arguments[1]]; };
  log(await args('a', 'b'));
  const arrow = async () => await this_();
  const this_ = () => id('flecha');
  log(await arrow());
  log(await (async function () { return this?.v; }).call({ v: 'this' }));
  log("fin");
})().catch(e => console.log('error', e.name, e.message));
