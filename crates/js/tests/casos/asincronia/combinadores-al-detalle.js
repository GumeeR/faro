// all, allSettled, any y race: resultados, vacíos, iterables que fallan y promesas ajenas.
const show = name => [
  v => console.log(name, 'cumplida', v),
  e => console.log(name, 'rechazada', e instanceof Error ? `${e.name}: ${e.message}` : e, e?.errors ?? ''),
];
const later = (v, n, fail) => {
  let p = Promise.resolve();
  while (n--) p = p.then(() => { });
  return p.then(() => { if (fail) throw v; return v; });
};
for (const name of ['all', 'allSettled', 'any', 'race']) {
  Promise[name]([]).then(...show(name + ' vacío'));
  Promise[name]([1, later(2, 3), 3]).then(...show(name + ' valores'));
  Promise[name]([later('lento', 9), later('rápido', 2)]).then(...show(name + ' orden'));
  Promise[name]([later('mal', 2, true), later('bien', 5)]).then(...show(name + ' con un rechazo'));
  Promise[name]([later('a', 4, true), later('b', 2, true)]).then(...show(name + ' todo rechazos'));
  Promise[name](5).then(...show(name + ' de un número'));
  Promise[name]().then(...show(name + ' sin nada'));
  Promise[name]('ab').then(...show(name + ' de un texto'));
  Promise[name](new Set([1, 1, 2])).then(...show(name + ' de un conjunto'));
  Promise[name]((function* () { yield 1; throw new Error('a medias'); })()).then(...show(name + ' iterador que falla'));
  Promise[name]([{ then(ok) { ok('parecida'); } }]).then(...show(name + ' parecida'));
  try { Promise[name].call(undefined, []); } catch (e) { console.log(name, e.message); }
  console.log(name, Promise[name].length);
}
let closed = 0;
const bad = {
  [Symbol.iterator]() { return { next: () => ({ value: 1, done: false }), return() { closed++; return {}; } }; },
};
class NoResolve extends Promise { static resolve() { throw new Error('resolve roto'); } }
NoResolve.all(bad).catch(e => console.log(e.message, closed));
class NotFn extends Promise { }
NotFn.resolve = 1;
NotFn.all([1]).catch(e => console.log(e.message));
const calls = [];
class Spy extends Promise { static resolve(v) { calls.push(v); return super.resolve(v); } }
Spy.all([1, 2]).then(v => console.log(v, v.constructor.name, calls.join()));
console.log(Spy.all([]) instanceof Spy);
Promise.all([{ then(ok) { ok(1); ok(2); } }, 5]).then(...show('all con quien resuelve dos veces'));
Promise.any([]).catch(
  e => console.log(
    e,
    e instanceof AggregateError,
    Object.keys(e),
    e.errors.length,
    Object.getOwnPropertyDescriptor(e, 'errors').enumerable,
  ),
);
Promise.allSettled([1, Promise.reject(new TypeError('t'))]).then(r => {
  console.log(r.map(x => Object.keys(x).join()).join('|'), r[1].reason.message);
});
Promise.race([new Promise(() => { }), later('gana', 1)]).then(...show('race con una pendiente'));
Promise.all(Array.from({ length: 500 }, (_, i) => later(i, i % 7))).then(
  v => console.log(v.length, v.every((x, i) => x === i)),
);
