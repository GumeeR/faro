// Parar y seguir dentro de lo que se ha llamado con `call`, `apply`, una función atada o un getter.
const hot = (f, n = 300) => { let last; for (let i = 0; i < n; i++) last = f(i); return last; };
const o = { id: 'o', get later() { return (async () => { await null; return this.id; })(); }, get steps() { return gen.call(this, 1); }, get failing() { return Promise.reject(new Error('luego')); } };
function* gen(...r) { const got = yield [this.id, ...r]; try { yield got; } finally { yield 'fin'; } }
const slow = async function (...r) { await null; const x = await o.later; return [this.id, x, ...r]; }, bound = slow.bind(o, 'fijo'), forward = async function () { await null; return slow.apply(this, arguments); }, rest = async (...r) => { await 1; return slow.call(o, ...r); }, spread = async (...r) => { const f = bound; await 1; return f(...r); };
const walk = (it) => [it.next(), it.next('dado'), it.return('fuera'), it.next(), it.next()].map((r) => `${r.value}/${r.done}`).join(' ');
console.log(hot(() => walk(gen.call(o, 1, 2))), hot(() => walk(gen.apply(o, [3]))), hot(() => walk(gen.bind(o, 4)())), hot(() => walk(o.steps)));
// Un getter y un setter que se usan dentro de un generador parado a medias.
const box = { n: 0, get x() { return this.n; }, set x(v) { this.n = v; } }; function* counts() { while (box.x < 5) { box.x += 1; yield box.x; } return slowly(...arguments); } const slowly = (...a) => a.length; console.log([...counts(1, 2)], (box.x = 4, [...function* () { const r = yield* counts(1, 2, 3); yield r; }()]));
(async () => {
  for (const f of [() => slow.call(o, 1), () => slow.apply(o, [1, 2]), () => bound(3), () => forward.call(o, 4, 5), () => rest(6, 7), () => spread(8), () => o.later]) { let last; for (let i = 0; i < 200; i++) last = await f(); console.log(last); }
  for (let i = 0; i < 200; i++) try { await o.failing; } catch (e) { if (i === 199) console.log(e.message); }
  const order = []; await Promise.all([forward.call(o, 'a').then((r) => order.push(r)), rest('b').then((r) => order.push(r)), bound('c').then((r) => order.push(r)), o.later.then((r) => order.push(r))]); console.log(order);
  async function* stream() { for (const k of arguments) yield* [await o.later, k]; } for await (const v of stream.apply(o, [1, 2])) console.log(v);
  const thrown = async function () { await null; throw new Error('tras esperar ' + arguments.length); }; for (const f of [() => thrown.call(o, 1), () => thrown.apply(o, [1, 2]), () => thrown.bind(o)()]) try { await f(); } catch (e) { console.log(e.stack.split('\n').slice(0, 2).join('|')); }
})();
