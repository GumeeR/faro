const log = [];
const a = [1, , 3, undefined];
const f = (...x) => { log.push(x.slice(0, 2)); return true; };
for (const m of [
  'forEach', 'map', 'filter', 'every', 'some', 'find', 'findIndex', 'findLast', 'findLastIndex', 'flatMap',
]) { const r = a[m](f); console.log(m, r, log.splice(0)); }
console.log(
  a.reduce((p, c, i) => p + '|' + c + i),
  a.reduceRight((p, c, i) => p + '|' + c + i),
  a.reduce((p, c) => p + 1, 0),
  [].reduce((p, c) => c, 'x'),
  [5].reduce(() => 1),
  [, 7].reduce(() => 1),
);
for (const g of [
  () => [].reduce((x, y) => x),
  () => [, ,].reduceRight((x, y) => x),
  () => [1].map(),
  () => [1].forEach(null),
  () => [].forEach({}),
  () => [1].reduce('x'),
  () => Array.prototype.map.call(null, x => x),
  () => Array.prototype.at.call(undefined),
]) try { g(); console.log('ok'); } catch (e) { console.log(e.name, e.message); }
const grow = [1, 2, 3];
let n = 0;
grow.forEach((x, i) => { n++; grow.push(x); });
console.log(n, grow.length);
const cut = [1, 2, 3, 4, 5];
const seen = [];
cut.forEach(x => { seen.push(x); if (x === 2) cut.length = 3; });
console.log(seen);
const del = [1, 2, 3];
const s2 = [];
del.forEach((x, i) => { s2.push(x); delete del[i + 1]; });
console.log(s2, del);
const mod = [1, 2, 3].map((x, i, l) => { l[i + 1] = 'm'; return x; });
console.log(mod);
console.log([1, 2, 3].map(function () { return this; }, 7).map(x => typeof x), [1].map(function () {
  'use strict';
  return this;
}, 7), ['1', '2', '3'].map(parseInt), [1, 2, 3, 4].filter((x, i, l) => l.indexOf(x) % 2), [[1, 2], [3]].flatMap(x => x), [1, 2].flatMap(x => [[x]]), [1, , 2].flatMap(x => x), [3, 4].every(x => x > 2), [].every(() => false), [].some(() => true));
console.log(Array.prototype.map.call('abc', x => x + x), Array.prototype.filter.call({
  length: 3, 0: 1, 2: 3,
}, () => true), Array.prototype.reduce.call('abc', (x, y) => y + x), Array.prototype.forEach.length, [].map.name, [1, 2, 3].entries().next(), [...[7, , 8].keys()], [...[7, , 8].values()], [...[7, , 8].entries()]);
