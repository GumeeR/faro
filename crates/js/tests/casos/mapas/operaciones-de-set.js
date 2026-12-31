// union, intersection y compañía: qué se pregunta al otro conjunto y en qué orden.
const like = (name, items) => ({
  get size() { console.log('  size de', name); return items.length; },
  get has() { console.log('  lee has de', name); return x => { console.log('  has', x); return items.includes(x); }; },
  get keys() {
    console.log('  lee keys de', name);
    return () => {
      const it = items[Symbol.iterator]();
      return { next: () => { const r = it.next(); console.log('  next', r.value); return r; }, return: () => { console.log('  cierra'); return {}; } };
    };
  },
});
const small = new Set([1, 2, 3]), big = new Set([1, 2, 3, 4, 5, 6]);
for (const method of ['union', 'intersection', 'difference', 'symmetricDifference', 'isSubsetOf', 'isSupersetOf', 'isDisjointFrom']) {
  console.log(method, small[method](like('otro', [3, 4])));
  console.log(method, small[method](new Set([3, 2, 1])), small[method](big), big[method](small), small[method](new Set()));
  console.log(method, new Set()[method](small), small[method](new Map([[1, 'x'], [7, 'y']])));
}
const attempt = (name, f) => { try { console.log(name, f()); } catch (e) { console.log(name, '!', String(e)); } };
attempt('sin nada', () => small.union());
attempt('un array', () => small.union([1]));
attempt('size NaN', () => small.union({ size: NaN, has() {}, keys() {} }));
attempt('size negativo', () => small.union({ size: -1, has() {}, keys() {} }));
attempt('size texto', () => small.union({ size: '2', has() {}, keys: () => [8, 9].values() }));
attempt('sin has', () => small.union({ size: 1, keys() {} }));
attempt('sin keys', () => small.union({ size: 1, has() {} }));
attempt('keys que no da un objeto', () => small.union({ size: 1, has() {}, keys: () => 5 }));
attempt('receptor equivocado', () => Set.prototype.union.call(new Map(), small));
attempt('infinito', () => small.isSubsetOf({ size: Infinity, has: () => true, keys() {} }));

// El orden del resultado.
console.log([...new Set([3, 1, 2]).union(new Set([0, 1, 5]))].join(), [...new Set([3, 1, 2]).intersection(new Set([2, 9, 3]))].join());
console.log([...new Set([1, 2, 3, 4]).intersection(new Set([4, 2]))].join(), [...new Set([1, 2]).symmetricDifference(new Set([3, 2, 0]))].join());
class Mine extends Set {}
console.log(new Mine([1]).union(new Set([2])).constructor.name);
// Borrar mientras se pregunta.
const shrinking = new Set([1, 2, 3, 4]);
console.log([...shrinking.difference({ size: 10, has(x) { shrinking.delete(x + 1); return false; }, keys() {} })].join(), shrinking.size);
