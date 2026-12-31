// Promise.withResolvers, Promise.try, Array.fromAsync y las colas que se cruzan.
const log = [];
const note = (...args) => log.push(
  args.map(x => (x instanceof Error ? String(x) : typeof x === 'object' ? JSON.stringify(x) : String(x))).join(' '),
);
const later = (value, turns = 2) => { let p = Promise.resolve(value); while (turns--) p = p.then(x => x); return p; };
(async () => {
  const { promise, resolve, reject } = Promise.withResolvers();
  note(
    Object.keys(Promise.withResolvers()),
    resolve.name === '',
    resolve.length,
    reject(new Error('primero')),
    resolve('tarde'),
  );
  await promise.catch(e => note('✗', e));
  class Mine extends Promise {}
  note(Mine.withResolvers().promise instanceof Mine, Mine.try(() => 1) instanceof Mine);
  try { Promise.withResolvers.call(5); } catch (e) { note(e); }
  note('try', await Promise.try((a, b) => a + b, 1, 2), await Promise.try(async () => 'async'), await Promise.try(() => {
    throw new Error('síncrono');
  }).catch(e => e));
  try { Promise.try.call(undefined, () => {}); } catch (e) { note(e); }
  note('try sin función', await Promise.try(5).catch(e => e));
  const order = [];
  Promise.try(() => order.push('try'));
  Promise.resolve().then(() => order.push('then'));
  order.push('fuera');
  await null;
  await null;
  note(order);

  // Array.fromAsync
  async function* numbers() { yield 1; yield later(2); yield 3; }
  note(await Array.fromAsync(numbers()), await Array.fromAsync([
    later('a'), 'b', later('c', 5),
  ]), await Array.fromAsync({
    length: 2, 0: later('x'), 1: 'y',
  }));
  note(
    await Array.fromAsync(numbers(), async (x, i) => later(x * 10 + i)),
    await Array.fromAsync(new Set([1, 2]), function (x) { return this.k + x; }, { k: 100 }),
  );
  for (const bad of [
    null,
    undefined,
    5,
    { length: 1, get 0() { throw new Error('getter'); } },
  ]) note(await Array.fromAsync(bad).catch(e => e));
  note(await Array.fromAsync([1], 5).catch(e => e));
  const closing = {
    [Symbol.asyncIterator]() { return this; },
    i: 0,
    async next() { return { value: this.i++, done: false }; },
    async return() { note('  cerrado'); return {}; },
  };
  note(await Array.fromAsync(closing, x => { if (x > 1) throw new Error('función'); return x; }).catch(e => e));
  note((await Array.fromAsync.call(class Coll { constructor(n) { this.n = n; } }, { length: 1, 0: 'z' })).n);

  // finally
  note(
    await later('v').finally(() => 'se ignora'),
    await later('v').finally(() => Promise.reject(new Error('pero esto no'))).catch(e => e),
    await Promise.reject(new Error('sigue')).finally(() => later(1)).catch(e => e),
  );
  note(await Promise.resolve(1).finally(5), await Promise.resolve({ then: undefined }).finally());
  const { then } = Promise.prototype;
  note(await new Promise(done => Promise.prototype.finally.call({
    constructor: Promise,
    then(a, b) { done([typeof a, typeof b, a === b]); },
  }, () => {})));

  // Quién llega antes.
  const race = [];
  const run = async (name, turns) => { for (let i = 0; i < turns; i++) { await null; race.push(name + i); } };
  await Promise.all([run('a', 3), run('b', 2), (async () => { await run('c', 1); race.push('c!'); })()]);
  note(race);
  const results = await Promise.allSettled([1, later(2), Promise.reject(3), { then: f => f(4) }, new Error('valor')]);
  note(results.map(r => r.status[0] + ':' + (r.value ?? r.reason)));
  note(await Promise.any([
    Promise.reject(1), later('gana', 5), later('segundo', 9),
  ]), await Promise.race([
    later('lento', 4), later('rápido', 1),
  ]), await Promise.any([]).catch(e => [e.name, e.errors.length, e.message]));
  console.log(log.join('\n'));
})();
