// Los métodos de `Iterator.prototype`: perezosos, y cierran lo que recorren.
const nat = function* () { let i = 0; try { while (true) yield i++; } finally { console.log('cerrado en', i); } };
console.log(nat().map(x => x * 2).filter(x => x % 3 === 0).drop(1).take(3).toArray());
console.log([1, 2, 3].values().map((x, i) => [x, i]).toArray(), nat().take(0).toArray(), [1, 2].values().flatMap(x => [x, x]).toArray(), [1, 2].values().flatMap(function* (x) {
  yield* Array(x).fill(x);
}).toArray());
console.log(
  nat().some(x => x > 3),
  nat().every(x => x < 3),
  nat().find(x => x > 5),
  [1, 2, 3].values().reduce((a, b) => a + b),
  [1, 2].values().reduce((a, b) => a + b, 10),
  [].values().reduce((a, b) => a, 'ini'),
);
[1, 2].values().forEach((x, i) => console.log(x, i));
for (const [n, f] of Object.entries({
  'map sin función': () => [].values().map(),
  'take negativo': () => [].values().take(-1),
  'take NaN': () => [].values().take(NaN),
  'take sin nada': () => [].values().take(),
  'drop texto': () => [].values().drop('x'),
  'reduce vacío': () => [].values().reduce((a, b) => a),
  'flatMap número': () => [1].values().flatMap(x => x).toArray(),
  'flatMap texto': () => [1].values().flatMap(x => 'ab').toArray(),
  'flatMap String': () => [1].values().flatMap(x => new String('ab')).toArray(),
  'no iterador': () => Iterator.prototype.map.call(5, x => x),
  'objeto': () => Iterator.prototype.map.call({ next: () => ({ done: true }) }, x => x).toArray(),
  'sin next': () => Iterator.prototype.map.call({}, x => x).toArray(),
  'new Iterator': () => new Iterator(),
  'Iterator()': () => Iterator(),
  'from 5': () => Iterator.from(5),
  'from texto': () => Iterator.from('ab').toArray(),
  'from objeto': () => Iterator.from({ next: () => ({ done: true }) }).toArray(),
  'from {}': () => Iterator.from({}).toArray(),
  'every sin función': () => nat().every(5),
})) try { console.log(n, f()); } catch (e) { console.log(n + ':', e.name, e.message); }
const wrapped = Iterator.from({
  i: 0,
  next() { return { value: this.i, done: this.i++ > 2 }; },
  return() { console.log('return'); return {}; },
});
console.log(
  wrapped instanceof Iterator,
  wrapped.toArray(),
  Object.getPrototypeOf(wrapped) !== Iterator.prototype,
  Iterator.from([1].values()) instanceof Iterator,
);
const h = nat().map(x => { if (x === 2) throw new Error('en map'); return x; });
console.log(h.next(), h.next());
try { h.next(); } catch (e) { console.log(e.message); }
console.log(h.next(), h.return());
const t = nat().take(5);
t.next();
console.log(t.return(), t.next(), t[Symbol.toStringTag], Object.getOwnPropertyNames(Object.getPrototypeOf(t)));
const lazy = [];
const m = [1, 2, 3].values().map(x => (lazy.push(x), x));
console.log(lazy.length);
m.next();
console.log(lazy);
console.log(
  Object.getOwnPropertyNames(Iterator.prototype).sort().join(),
  Object.getOwnPropertyNames(Iterator).sort().join(),
  Iterator.prototype[Symbol.toStringTag],
);
class Count extends Iterator {
  n = 3;
  next() { return this.n-- > 0 ? { value: this.n, done: false } : { done: true }; }
}
console.log(new Count().map(x => x + 1).toArray(), [...new Count()], new Count().take(1).toArray());
console.log(
  [1, 2, 3, 4, 5].values().drop(2).toArray(),
  [1].values().drop(5).toArray(),
  [1, 2, 3].values().take(Infinity).toArray(),
  new Set([3, 1]).values().map(String).toArray(),
  new Map([[1, 2]]).entries().toArray(),
);
const once = [1, 2, 3].values();
console.log(once.take(1).toArray(), once.toArray());
const desc = Object.getOwnPropertyDescriptor(Iterator.prototype, Symbol.toStringTag);
console.log(typeof desc.get, typeof desc.set);
if (Iterator.concat) console.log([...Iterator.concat([1], new Set([2]), (function* () { yield 3; })())]);
