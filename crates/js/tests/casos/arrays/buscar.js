const a = [1, 'a', NaN, , null, undefined, 1, -0, {}, 2n];
for (const v of [
  1, 'a', NaN, null, undefined, 0, -0, 2n, 2, 'b', {},
]) console.log(typeof v === 'bigint' ? '2n' : v, a.indexOf(v), a.lastIndexOf(v), a.includes(v));
console.log(
  [1, 2, 1, 2].indexOf(2, 2),
  [1, 2, 1, 2].indexOf(2, -1),
  [1, 2, 1, 2].indexOf(1, -1),
  [1, 2, 1].lastIndexOf(1, 1),
  [1, 2, 1].lastIndexOf(1, -2),
  [1, 2, 1].lastIndexOf(1, undefined),
  [1].indexOf(1, 5),
  [1].includes(1, 5),
  [1].includes(1, -5),
  [, 1].includes(undefined),
  [, 1].indexOf(undefined),
  [].includes(undefined),
  [1, 2].indexOf(),
  [1, undefined].indexOf(),
);
console.log(
  [5, 6, 7].at(0), [5, 6, 7].at(-1), [5, 6, 7].at(3), [5, 6, 7].at(-4), [5, 6, 7].at(1.7), [5, 6, 7].at('1'),
  [5, 6, 7].at(NaN), [5, 6, 7].at(), [5, 6, 7].at(Infinity),
);
console.log(
  [4, 5, 6].find(x => x > 4),
  [4, 5, 6].findLast(x => x < 6),
  [4, 5, 6].findIndex(x => x > 9),
  [4, 5, 6].findLastIndex(x => x === 4),
  [1, , 3].find((x, i) => i === 1),
  [1, , 3].findIndex(x => x === undefined),
);
const sparse = [];
sparse[3000000] = 'z';
console.log(sparse.indexOf('z'), sparse.lastIndexOf('z'), sparse.length);
let k = 0;
sparse.forEach(() => k++);
console.log(k, sparse.reduce((x, y) => x + y, ''), sparse.some(x => x === 'z'), sparse.filter(() => true));
const g = { length: 5, get 1() { this[3] = 'nuevo'; return 'g'; } };
console.log(Array.prototype.indexOf.call(g, 'nuevo'), Array.prototype.join.call(g));
let r = 0;
const big = Array.from({ length: 5000 }, (_, i) => i);
for (let i = 0; i < 50; i++) r += big.indexOf(i * 100) + big.lastIndexOf(i) + (big.includes(-i) ? 1 : 0);
console.log(r);
