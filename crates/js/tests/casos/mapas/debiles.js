// WeakMap, WeakSet, WeakRef y FinalizationRegistry: lo que se ve sin que pase el recolector.
const t = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', `${e.name}: ${e.message}`); }
};
const k = {}, f = () => { }, s = Symbol('clave');
const wm = new WeakMap([[k, 1], [f, 2], [s, 3], [Symbol.iterator, 4]]);
console.log(
  wm.get(k), wm.get(f), wm.get(s), wm.get(Symbol.iterator), wm.get({}), wm.has(k), wm.has('x'), wm.get('x'),
  wm.delete(k), wm.delete(k), wm.delete(1), wm.has(k), wm.set(k, k) === wm, wm.get(k) === k,
);
for (const bad of [1, 'a', null, undefined, true, 1n, Symbol.for('registrado')]) {
  t(`WeakMap.set(${String(bad)})`, () => wm.set(bad, 1));
  t(`WeakSet.add(${String(bad)})`, () => new WeakSet().add(bad));
  t(`WeakRef(${String(bad)})`, () => new WeakRef(bad));
}
const ws = new WeakSet([k, f]);
console.log(ws.has(k), ws.has({}), ws.add(k) === ws, ws.delete(k), ws.has(k), ws.has(1), ws.delete(1));
const wr = new WeakRef(k);
console.log(wr.deref() === k, new WeakRef(s).deref() === s, wm, ws, wr, Object.prototype.toString.call(wr));
t('sin new', () => WeakMap());
t('sin new 2', () => WeakRef(k));
t('receptor', () => WeakMap.prototype.get.call(new Map(), k));
t('receptor 2', () => WeakRef.prototype.deref.call({}));
const fr = new FinalizationRegistry(() => { });
t('register', () => fr.register(k, 'dato'));
t('register con uno mismo', () => fr.register(k, k));
t('register de un número', () => fr.register(1));
t('ficha mala', () => fr.register(k, 1, 1));
t('unregister', () => [fr.register(k, 1, f), fr.unregister(f), fr.unregister(f), fr.unregister(k)].join());
t('unregister mal', () => fr.unregister(1));
t('sin función', () => new FinalizationRegistry());
console.log(fr, FinalizationRegistry.length, WeakRef.length);
const priv = new WeakMap();
class Counter {
  constructor() { priv.set(this, 0); }
  inc() { priv.set(this, priv.get(this) + 1); return priv.get(this); }
}
const c = new Counter();
c.inc();
console.log(c.inc(), new Counter().inc(), priv.has(c));
t('congelado', () => { const frozen = Object.freeze({}); return new WeakMap([[frozen, 'vale']]).get(frozen); });
t('proxy como clave', () => {
  const p = new Proxy(k, {});
  wm.set(p, 'proxy');
  return [wm.get(p), wm.get(k) === k].join();
});
const chain = new WeakMap();
let head = {};
const first = head;
for (let i = 0; i < 1000; i++) { const next = {}; chain.set(head, next); head = next; }
let n = 0;
for (let x = first; chain.has(x); x = chain.get(x)) n++;
console.log(n);
t('getOrInsert', () => [new WeakMap().getOrInsert(k, 5), new WeakMap([[k, 1]]).getOrInsertComputed(k, () => 2)].join());
