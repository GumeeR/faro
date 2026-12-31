const wait = (n, v, fail) => new Promise((a, b) => {
  let k = n;
  (function step() { k-- ? Promise.resolve().then(step) : fail ? b(v) : a(v); })();
});
const show = (n, p) => p.then(
  v => console.log(n, 'sí', v),
  e => console.log(
    n,
    'no',
    e instanceof AggregateError ? [e.message, e.errors] : e instanceof Error ? e.name + ': ' + e.message : e,
  ),
);
(async () => {
  await show('all', Promise.all([wait(3, 'a'), wait(1, 'b'), 'c']));
  await show('all vacío', Promise.all([]));
  await show('all falla', Promise.all([wait(5, 'a'), wait(1, 'mal', true), wait(2, 'peor', true)]));
  await show('all texto', Promise.all('ab'));
  await show('all no iterable', Promise.all(5));
  await show('all sin nada', Promise.all());
  await show('allSettled', Promise.allSettled([wait(2, 1), wait(1, 'x', true), 3]));
  await show('race', Promise.race([wait(3, 'lenta'), wait(1, 'rápida')]));
  await show('race falla', Promise.race([wait(3, 'lenta'), wait(1, 'rápida', true)]));
  await show('any', Promise.any([wait(1, 'x', true), wait(3, 'bien'), wait(4, 'tarde')]));
  await show('any falla', Promise.any([wait(1, 'x', true), wait(2, 'y', true)]));
  await show('any vacío', Promise.any([]));
  await show('all con thenable', Promise.all([{ then(f) { f('t'); } }]));
  await show('all con iterador que falla', Promise.all({ *[Symbol.iterator]() { yield 1; throw 'iter'; } }));
  const closed = {
    i: 0,
    [Symbol.iterator]() { return this; },
    next() { return { value: this.i++, done: false }; },
    return() { console.log('cerrado'); return {}; },
  };
  await show('resolve que lanza', Promise.all.call(Object.assign(function (e) { return new Promise(e); }, {
    resolve() { throw 'resolve'; },
  }), closed));
  class P extends Promise { }
  const pa = P.all([1]);
  console.log(pa instanceof P, P.race([]) instanceof P);
  await show('de subclase', pa);
  const calls = [];
  const C = function (ex) { ex(v => calls.push(['sí', v]), v => calls.push(['no', v])); };
  C.resolve = v => ({ then(a) { a(v); a(v); } });
  Promise.all.call(C, [1, 2]);
  Promise.any.call(C, [7]);
  Promise.allSettled.call(C, [8]);
  Promise.race.call(C, [9]);
  console.log(calls);
  try { Promise.all.call(function () { }, []); } catch (e) { console.log(e.name, e.message); }
  try { new AggregateError(); } catch (e) { console.log(e.name, e.message); }
  const ag = new AggregateError([1, 2], 'msg', { cause: 'c' });
  console.log(ag.errors, ag.message, ag.cause, ag.name, Object.keys(ag), ag instanceof Error, String(ag));
  const big = await Promise.all(Array.from({ length: 1000 }, (_, i) => i % 2 ? i : Promise.resolve(i)));
  console.log(big.length, big[999], big.every((x, i) => x === i));
})();
