// A dónde señalan los errores de `yield`, `yield*` y `await`, y si citan lo que se recorría.
const where = e => { const m = e.stack.split('\n').filter(l => l.includes('.js:')).map(l => l.slice(l.lastIndexOf('.js:') + 4).replace(')', '')); return m[0] + ' ' + e.message; };
const o = { f() { return 5; }, u: undefined, n: null, five: 5 }, five = 5, und = undefined;
const boom = () => { throw new Error('boom'); };
const bad = { get then() { throw new Error('then'); } };
const good = { [Symbol.iterator]: () => ({ next: () => ({ done: false }), return: 5, throw: 5 }) };
const bnext = { [Symbol.iterator]: () => ({ next: 5 }) };
const t = (n, g) => { try { const i = g(); i.next(); i.next(); console.log(n, 'nada'); } catch (e) { console.log(n, where(e)); } };
const r = (n, g) => { const i = g(); i.next(); try { i.return(1); console.log(n, 'nada'); } catch (e) { console.log(n, where(e)); } };
const h = (n, g) => { const i = g(); i.next(); try { i.throw(1); console.log(n, 'nada'); } catch (e) { console.log(n, where(e)); } };
t(1, function* () { yield* five; });
t(2, function* () { yield* o.five; });
t(3, function* () { yield* o.f(); });
t(4, function* () { yield* 5; });
t(5, function* () { yield* und; });
t(6, function* () { yield* null; });
t(7, function* () { yield* (1, five); });
t(8, function* () { yield* (five ? five : five); });
t(9, function* () { yield* {}; });
t(10, function* () { yield* { [Symbol.iterator]: 5 }; });
t(11, function* () { yield* { [Symbol.iterator]() { return 5; } }; });
t(12, function* () { yield* { [Symbol.iterator]() { return {}; } }; });
t(13, function* () { yield* bnext; });
t(14, function* () { yield* (() => 5); });
t(15, function* () { yield* function () { }; });
t(16, function* () { yield* class { }; });
t(17, function* () { yield* this; });
t(18, function* () { yield* (o, o.u); });
t(19, function* () { yield* `a${five}`.x; });
t(20, function* () { yield* !five; });
t(21, function* () { yield* -five; });
t(22, function* () { yield* five + five; });
t(23, function* () { yield* (five || five); });
t(24, function* () { yield* (und ?? five); });
t(25, function* () { yield* [][0]; });
t(26, function* () { const x = 5; yield* x; });
t(27, function* () { yield* new Map(five); });
t(28, function* () { yield* (yield 1); });
t(29, function* () { yield* o?.five; });
t(30, function* () { yield* undeclared; });
t(31, function* () { yield undeclared; });
t(32, function* () { let x = yield* five; });
t(33, function* () { return yield* five; });
t(34, function* () { o.f(yield* five); });
t(35, function* () { yield (yield* five); });
r(40, function* () { yield* good; });
r(41, function* () { yield* { [Symbol.iterator]: () => ({ next: () => ({ done: false }), return: boom }) }; });
r(42, function* () { yield* { [Symbol.iterator]: () => ({ next: () => ({ done: false }), return: () => 5 }) }; });
h(43, function* () { yield* good; });
h(44, function* () { yield* { [Symbol.iterator]: () => ({ next: () => ({ done: false }) }) }; });
h(45, function* () { yield* { [Symbol.iterator]: () => ({ next: () => ({ done: false }), throw: boom }) }; });
r(46, function* () { try { yield 1; } finally { boom(); } });
r(47, function* () { try { yield 1; } finally { undeclared; } });
const a = async (n, g, m = 'next') => { const i = g(); try { await i.next(); await i[m](bad); console.log(n, 'nada'); } catch (e) { console.log(n, where(e)); } };
(async () => {
  await a(50, async function* () { yield bad; });
  await a(51, async function* () { yield o.f(bad), bad; });
  await a(52, async function* () { await bad; });
  await a(53, async function* () { await (1, bad); });
  await a(54, async function* () { return bad; });
  await a(55, async function* () { yield* five; });
  await a(56, async function* () { yield* o.five; });
  await a(57, async function* () { yield* bnext; });
  await a(58, async function* () { yield* { [Symbol.asyncIterator]() { return { next: boom }; } }; });
  await a(59, async function* () { yield* { [Symbol.asyncIterator]() { return { next: () => 5 }; } }; });
  await a(60, async function* () { yield 1; }, 'return');
  await a(62, async function* () { yield* good; }, 'throw');
  await a(63, async function* () { yield 1; undeclared; });
  await a(64, async function* () { for await (const x of [bad]) ; });
  await a(65, async function* () { yield* [bad]; });
  try { await (async () => { await bad; })(); } catch (e) { console.log(66, where(e)); }
  try { await (async () => { return bad; })(); } catch (e) { console.log(67, where(e)); }
  try { await (async () => bad)(); } catch (e) { console.log(68, where(e)); }
  try { await (async () => { const x = await bad; })(); } catch (e) { console.log(69, where(e)); }
  try { await (async () => { const x = 1 + await bad; })(); } catch (e) { console.log(70, where(e)); }
  try { await (async () => { o.f(await bad); })(); } catch (e) { console.log(71, where(e)); }
  try { await (async () => { o.f(await o.zz.x); })(); } catch (e) { console.log(72, where(e)); }
})();
