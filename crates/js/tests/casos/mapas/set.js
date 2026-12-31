// Set y sus operaciones entre conjuntos.
const t = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', `${e.name}: ${e.message}`); }
};
const s = new Set([1, '1', 1, NaN, NaN, 0, -0, null, undefined, 'a']);
console.log(s, s.size, s.has(NaN), s.has(-0), s.has(2));
console.log(s.add(5) === s, s.delete(5), s.delete(5), [...s.keys()].length === [...s.values()].length, [...new Set('hola')].join(''), [
  ...new Set([3, 1, 2]).entries(),
].join('|'));
console.log(
  Set.prototype.keys === Set.prototype.values,
  Set.prototype[Symbol.iterator] === Set.prototype.values,
  Set.length,
);
const a = new Set([1, 2, 3, 4]), b = new Set([3, 4, 5]);
for (const op of [
  'union', 'intersection', 'difference', 'symmetricDifference', 'isSubsetOf', 'isSupersetOf', 'isDisjointFrom',
]) console.log(op, a[op](b), b[op](a), a[op](new Set()), new Set()[op](a), a[op](a));
t('con un Map', () => a.union(new Map([[9, 'x'], [1, 'y']])));
t('intersección con un Map', () => a.intersection(new Map([[9, 'x'], [1, 'y']])));
t('con un array', () => a.union([1, 2]));
t('con nada', () => a.union());
t('con un parecido', () => a.union({ size: 2, has: () => true, keys: () => [7, 8].values() }));
t('size NaN', () => a.union({ size: NaN, has() { }, keys() { } }));
t('size negativo', () => a.union({ size: -1, has() { }, keys() { } }));
t('sin has', () => a.union({ size: 1, keys() { } }));
t('sin keys', () => a.union({ size: 1, has() { } }));
t('keys que no da un iterador', () => a.union({ size: 1, has() { }, keys: () => 1 }));
// Según cuál sea el mayor se recorre uno o se pregunta al otro.
const spy = (items, size = items.length) => ({
  size,
  has(x) { log.push('has ' + x); return items.includes(x); },
  keys() { log.push('keys'); return items.values(); },
});
let log = [];
for (const op of [
  'union', 'intersection', 'difference', 'symmetricDifference', 'isSubsetOf', 'isSupersetOf', 'isDisjointFrom',
]) for (const items of [[1, 2], [2, 3, 4, 5, 6, 7]]) {
  log = [];
  const r = a[op](spy(items));
  console.log(op, items.length, r instanceof Set ? [...r].join() : r, '|', log.join(' '));
}
t('orden de la intersección', () => [
  [...new Set([1, 2, 3]).intersection(new Set([3, 2]))].join(),
  [...new Set([1, 2, 3]).intersection(new Set([4, 3, 2, 1]))].join(),
].join(' '));
t('cambiar mientras se pregunta', () => {
  const base = new Set([1, 2, 3]);
  return [...base.difference({ size: 10, has(x) { base.delete(x + 1); return false; }, keys() { } })].join();
});
t('el resultado no hereda la clase', () => {
  class S extends Set { }
  return new S([1]).union(new Set([2])).constructor.name;
});
t('receptor equivocado', () => Set.prototype.union.call(new Map(), a));
t('size ajeno', () => Object.getOwnPropertyDescriptor(Set.prototype, 'size').get.call([]));
const live = new Set([1, 2, 3]), seen = [];
for (const x of live) { seen.push(x); live.delete(x); if (seen.length < 6) live.add(x + 10); }
console.log(seen.join(), live.size);
const deep = new Set([new Set([1, new Set(['x'])]), { a: new Set() }, [new Set([1])]]); console.log(deep);
console.log(new Set([1, 2, 3].map(String)), new Set(), new (class Mine extends Set { })([1]), [new Set([[]])]);
t('forEach', () => {
  const r = [];
  new Set(['a', 'b']).forEach((v, k, set) => r.push(v + k + set.size));
  return r.join();
});
