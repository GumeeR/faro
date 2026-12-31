// Un generador asíncrono atiende sus peticiones de una en una, aunque lleguen todas a la vez.
const log = [];
const note = (...args) => log.push(args.map(x => (typeof x === 'object' ? JSON.stringify(x) : String(x))).join(' '));
const later = (value, turns = 1) => {
  let p = Promise.resolve(value);
  while (turns-- > 0) p = p.then(x => x);
  return p;
};
async function* counter(limit) {
  try {
    for (let i = 0; i < limit; i++) { note('  antes de', i); const got = yield i; note('  recibe', got); }
    return 'fin';
  } catch (e) {
    note('  captura', e.message);
    yield 'rescatado';
  } finally {
    note('  finally');
    await null;
    note('  finally después de esperar');
  }
}
const step = (name, promise) => promise.then(r => note(name, r), e => note(name, 'falla', e?.message ?? e));
(async () => {
  let g = counter(2);
  await Promise.all([step('1', g.next('a')), step('2', g.next('b')), step('3', g.next('c')), step('4', g.next('d'))]);
  note('--- return en la cola');
  g = counter(3);
  await Promise.all([
    step('next', g.next()),
    step('return', g.return(later('valor', 3))),
    step('next', g.next()),
    step('throw', g.throw(new Error('tarde'))),
  ]);
  note('--- throw en la cola');
  g = counter(3);
  await Promise.all([
    step('next', g.next()),
    step('throw', g.throw(new Error('mío'))),
    step('next', g.next()),
    step('next', g.next()),
  ]);
  note('--- sin empezar');
  g = counter(3);
  await Promise.all([step('return', g.return(1)), step('next', g.next())]);
  g = counter(3);
  await Promise.all([step('throw', g.throw(new Error('pronto'))), step('next', g.next())]);
  g = counter(3);
  await step('return de una promesa rechazada', g.return(Promise.reject(new Error('rechazada'))));
  note('--- yield de promesas');
  async function* promises() {
    try {
      yield later('p', 2);
      yield Promise.reject(new Error('en yield'));
    } catch (e) { note('  dentro', e.message); return later('devuelta'); }
  }
  g = promises();
  await step('1', g.next());
  await step('2', g.next());
  await step('3', g.next());
  note('--- yield*');
  async function* inner() {
    try { const x = yield 1; note('  inner recibe', x); yield 2; } finally { note('  inner finally'); }
    return 'inner';
  }
  async function* outer() { note('  devuelve', yield* inner()); note('  sync', yield* [later('s1'), 's2']); }
  g = outer();
  for (const value of ['x', 'y', 'z', 'w', 'v', 'u']) await step('next ' + value, g.next(value));
  g = outer();
  await g.next();
  await step('return', g.return('R'));
  await step('next', g.next());
  note('--- receptor equivocado');
  await step('next', counter.prototype.next?.call?.({}) ?? Promise.resolve('sin next'));
  await step('next', Object.getPrototypeOf(counter.prototype).next.call({}));
  await step('return', Object.getPrototypeOf(counter.prototype).return.call(5, 1));
  note(Object.prototype.toString.call(g), g[Symbol.asyncIterator]() === g, typeof g[Symbol.iterator]);
  console.log(log.join('\n'));
})();
