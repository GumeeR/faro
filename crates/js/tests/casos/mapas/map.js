// Map: igualdad de claves, orden, y recorridos mientras cambia.
const t = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', `${e.name}: ${e.message}`); }
};
const m = new Map([
  [NaN, 'nan'], [0, 'cero'], ['0', 'texto'], [null, 'nulo'], [undefined, 'indefinido'], [1n, 'grande'],
]);
console.log(
  m.get(NaN), m.get(-0), m.get(0), m.get('0'), m.get(null), m.get(undefined), m.get(), m.get(1n), m.get(1), m.size,
);
m.set(-0, 'otra vez');
console.log([...m.keys()].map(k => Object.is(k, -0)), Object.is([...new Map([[-0, 1]]).keys()][0], 0));
console.log(m.set('x', 1) === m, m.delete('x'), m.delete('x'), m.has('x'), m.has(undefined));
const o = {}, f = () => { }; const byRef = new Map([[o, 'objeto'], [f, 'función'], [{}, 'otro']]);
console.log(byRef.get(o), byRef.get({}), byRef.get(f), byRef);
t('sin new', () => Map());
t('no iterable', () => new Map(5));
t('elementos que no son pares', () => new Map([1, 2]));
t('pares cortos', () => new Map([[1], []]));
t('null y undefined', () => new Map(null).size + new Map(undefined).size);
t('de otro mapa', () => new Map(new Map([[1, 2]])));
t('receptor equivocado', () => Map.prototype.get.call(new Set(), 1));
t('size sin mapa', () => Map.prototype.size);
t('set sobrescrito', () => {
  class Loud extends Map { set(k, v) { return super.set(k, v + '!'); } }
  return new Loud([['a', 1], ['b', 2]]);
});
t('set que no es función', () => { class Bad extends Map { } Bad.prototype.set = 1; return new Bad([[1, 2]]); });
t('el iterador se cierra si falla', () => {
  let closed = 0;
  const it = {
    [Symbol.iterator]() { return { next: () => ({ value: 1, done: false }), return() { closed++; return {}; } }; },
  };
  try { new Map(it); } catch (e) { return closed + e.message; }
});
// Recorrer y cambiar a la vez.
const live = new Map([[1, 'a'], [2, 'b'], [3, 'c']]); const seen = [];
for (const [k] of live) {
  seen.push(k);
  if (k === 1) { live.delete(2); live.set(4, 'd'); }
  if (k === 3) { live.delete(1); live.set(1, 'de nuevo'); }
  if (seen.length > 10) break;
}
console.log(seen.join(), [...live]);
const log = [];
new Map([[1, 'a'], [2, 'b']]).forEach(function (v, k, map) {
  log.push(v, k, map.size, this.t);
  if (k === 1) { map.delete(1); map.set(3, 'c'); }
}, { t: 'esto' });
console.log(log.join());
t('forEach sin función', () => new Map([[1, 1]]).forEach(1));
const cleared = new Map([[1, 1], [2, 2]]), it = cleared.keys();
it.next();
cleared.clear();
cleared.set(9, 9);
console.log(it.next(), it.next(), it.next());
const done = new Map().entries();
console.log(done.next(), done.next(), Object.prototype.toString.call(done), done[Symbol.iterator]() === done);
t('next ajeno', () => new Map().keys().next.call(new Set().keys()));
console.log(Map.prototype.entries === Map.prototype[Symbol.iterator], Map.length, new Map([[1, { a: [1, { b: 2 }] }]]));
console.log(Map.groupBy([1, 2, 3, 4, 5], x => (x % 2 ? 'impar' : 'par')), Map.groupBy('abca', c => c).get('a'));
t('groupBy con claves raras', () => [
  ...Map.groupBy([-0, 0, NaN, NaN], x => x).entries(),
].map(([k, v]) => `${Object.is(k, -0)}:${v.length}`).join());
t('getOrInsert', () => {
  const g = new Map([['a', 1]]);
  return [
    g.getOrInsert('a', 5),
    g.getOrInsert('b', 6),
    g.getOrInsertComputed('c', k => k + '!'),
    g.getOrInsertComputed('a', () => 'nunca'),
    g.size,
  ].join();
});
// Muchos elementos, borrando la mitad.
const big = new Map();
for (let i = 0; i < 20000; i++) big.set('k' + i, i);
for (let i = 0; i < 20000; i += 2) big.delete('k' + i);
let sum = 0;
for (const v of big.values()) sum += v;
console.log(big.size, sum, big.get('k1'), big.get('k2'), [...big.keys()].slice(0, 3).join());
class Sub extends Map { constructor(x) { super(x); this.extra = 1; } }
console.log(new Sub([[1, 2]]), new Sub() instanceof Map, Object.prototype.toString.call(new Sub()));
