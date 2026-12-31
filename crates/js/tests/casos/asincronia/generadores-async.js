async function* g() {
  const a = yield 1;
  console.log('recibe', a);
  try { yield Promise.resolve(2); } finally { console.log('fin'); }
  return 3;
}
(async () => {
  let it = g();
  console.log(await it.next(), await it.next('A'), await it.next(), await it.next());
  it = g();
  console.log(await Promise.all([it.next(), it.next('x'), it.next(), it.next()]));
  it = g();
  console.log(await it.return('r'), await it.next());
  it = g();
  await it.next();
  await it.next();
  console.log(await it.return(Promise.resolve('rp')), await it.next());
  it = g();
  try { await it.throw(new Error('t')); } catch (e) { console.log(e.message); }
  console.log(await it.next());
  it = g();
  await it.next();
  await it.next();
  await it.throw('dentro').catch(e => console.log('sale', e));
  const order = [];
  async function* slow() {
    for (let i = 0; i < 3; i++) { order.push('antes ' + i); await null; yield i; order.push('después ' + i); }
  }
  for await (const x of slow()) order.push('usa ' + x);
  console.log(order.join());
  async function* rej() { yield Promise.reject('rechazada'); }
  try { for await (const x of rej()); } catch (e) { console.log(e); }
  async function* del() {
    yield* [1, Promise.resolve(2)];
    const r = yield* (async function* () { yield 'i'; return 'ret'; })();
    yield r;
    yield* {
      [Symbol.asyncIterator]() {
        let i = 0;
        return {
          async next() { return { value: i, done: i++ > 1 }; },
          async return(v) { console.log('return', v); return { value: v, done: true }; },
        };
      },
    };
  }
  const all = [];
  for await (const x of del()) all.push(x);
  console.log(all);
  it = del();
  for (let i = 0; i < 5; i++) await it.next();
  console.log(await it.return('R'));
  async function* brk() { try { yield 1; yield 2; } finally { await null; console.log('cerrado'); } }
  for await (const x of brk()) break;
  const f = async () => { for await (const x of brk()) return 'sale'; };
  console.log(await f());
  try { for await (const x of brk()) throw 'cuerpo'; } catch (e) { console.log(e); }
  console.log(
    Object.prototype.toString.call(g()),
    g()[Symbol.asyncIterator]() !== undefined,
    typeof g()[Symbol.iterator],
    Object.getOwnPropertyNames(Object.getPrototypeOf(g.prototype)),
  );
  try {
    g.prototype.next.call({}).catch(e => console.log(e.name, e.message));
  } catch (e) { console.log('lanza', e.message); }
  await null;
  await null;
  const results = [];
  const p = slow();
  p.next().then(v => results.push(v.value));
  p.return('z').then(v => results.push(v));
  p.next().then(v => results.push(v));
  for (let i = 0; i < 20; i++) await null;
  console.log(results);
  async function* ret() { return Promise.resolve('promesa'); }
  console.log(await ret().next());
  async function* thr() { try { yield 1; } catch (e) { yield 'c' + e; } }
  it = thr();
  await it.next();
  console.log(await it.throw('E'), await it.next());
  async function* noawait() { yield { then(f) { f('desenvuelto'); } }; }
  console.log((await noawait().next()).value);
  const o = { async *m() { yield this.k; }, k: 'k' };
  console.log((await o.m().next()).value);
  class C { static async *s() { yield 's'; } async *[Symbol.asyncIterator]() { yield* [1, 2]; } }
  for await (const x of new C()) console.log(x);
  console.log((await C.s().next()).value);
  async function* inf() { let i = 0; while (true) yield i++; }
  let n = 0;
  for await (const x of inf()) if (++n > 100) break;
  console.log(n);
  async function* y() { console.log(await (yield 1)); console.log((yield 2) + (yield 3)); }
  it = y();
  await it.next();
  await it.next(Promise.resolve('esperado'));
  await it.next(10);
  await it.next(5); })();
