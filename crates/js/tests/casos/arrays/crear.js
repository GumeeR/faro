console.log(new Array(3), new Array(3).length, new Array(1, 2), new Array('3'), Array(2), Array.of(3), Array.of(), Array.from('añ😀'), Array.from({ length: 3 }), Array.from({
  length: 2, 0: 'a', 1: 'b', 2: 'c',
}), Array.from([1, 2, 3], x => x * 2), Array.from({ length: 3 }, (_, i) => i * i), Array.from(new Set([1, 1, 2])), Array.from(new Map([[1, 2]])), Array.from([1, , 3]), Array.from(5), Array.from([]));
console.log(Array.from([1, 2], function (x) { return this.k + x; }, { k: 10 }));
for (const n of [-1, 1.5, 2 ** 32, NaN]) try { new Array(n); } catch (e) { console.log(e.name, e.message); }
for (const f of [
  () => Array.from(null),
  () => Array.from([1], 1),
  () => Array.from({ [Symbol.iterator]: 1 }),
]) try { f(); } catch (e) { console.log(e.name, e.message); }
class L extends Array { sum() { return this.reduce((a, b) => a + b, 0); } }
const l = L.from([1, 2, 3]);
console.log(
  l, l.sum(), l.map(x => x * 2) instanceof L, l.map(x => x * 2).sum(), L.of(7), new L(3), l.filter(x => x > 1),
  l.concat([4]), l.slice(1), [].concat(l) instanceof L, l.length, Array.isArray(l), l.toSorted() instanceof L,
);
class M extends Array { static get [Symbol.species]() { return Array; } }
console.log(new M(1, 2, 3).map(x => x) instanceof M, new M(1, 2, 3).map(x => x));
function C(...a) { this.args = a; }
const c = Array.from.call(C, [5, 6]);
console.log(c.args, c.length, c[1], Array.of.call(C, 9).args);
console.log(Array.from.call(Object, [1]), Array.from({ length: '2' }), Array.from({ length: -1 }), Array.isArray(new Proxy([], {})), Array.isArray({
  __proto__: Array.prototype,
}), Array.isArray(Array.prototype), Array.isArray());
const it = { *[Symbol.iterator]() { yield 1; yield 2; } };
console.log(Array.from(it), [...it, ...it], Array.from(it, (x, i) => [i, x]));
const log = [];
const closing = {
  [Symbol.iterator]: () => ({ next: () => ({ value: 1, done: false }), return() { log.push('cerrado'); return {}; } }),
};
try { Array.from(closing, () => { throw new Error('basta'); }); } catch (e) { console.log(e.message, log); }
