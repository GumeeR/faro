console.log(
  [1, 2, 3].join(),
  [1, 2, 3].join('-'),
  [1, null, undefined, , 'x'].join('|'),
  [].join(),
  [[1, [2]], [3]].join(';'),
  [1, 2].join(undefined),
  [1, 2].join(null),
  [1, 2].join(''),
  [{}].join(),
  new Array(4).join('ab'),
  [true, 1n, 1.5].join(),
);
const c = [1];
c.push(c, [c]);
console.log(c.join(), String(c), `${[c, 2]}`);
const o = { length: 2, 0: 'p', join: 5 };
console.log(
  Array.prototype.toString.call(o),
  Array.prototype.toString.call({ join: () => 'mío' }),
  Array.prototype.toString.call(5),
  Array.prototype.join.call('abc', '.'),
);
console.log([1, 2, 3, 4, 5].slice(1, 3), [1, 2, 3].slice(-2), [1, 2, 3].slice(), [1, 2, 3].slice(2, 1), [1, , 3].slice(0, 3), [1, 2, 3].slice(undefined, 2), Array.prototype.slice.call({
  length: 3, 0: 'a', 2: 'c',
}), Array.prototype.slice.call('hola', 1, 3));
console.log([1].concat(2, [3, [4]], 'x', { length: 1, 0: 'n' }, [, 5]), [].concat(), [, 1].concat([, 2]).length, [].concat({
  [Symbol.isConcatSpreadable]: true, length: 2, 0: 'e',
}), [1].concat(Object.assign([2], {
  [Symbol.isConcatSpreadable]: false,
})), Array.prototype.concat.call(1, 2), Array.prototype.concat.call('ab', ['c']));
console.log([1, [2, [3, [4, [5]]]]].flat(), [1, [2, [3, [4]]]].flat(2), [1, [2, [3, [4]]]].flat(Infinity), [1, [2]].flat(0), [, [, 1]].flat(), [1, [2, [3]]].flat(-1), [[1, 2]].flat('1'), [
  1, { length: 1, 0: 2 },
].flat());
console.log(
  [1, 2, 3, 4, 5].copyWithin(0, 3),
  [1, 2, 3, 4, 5].copyWithin(1, 0, 3),
  [1, 2, 3, 4, 5].copyWithin(-2),
  [1, , 3, 4].copyWithin(2, 0),
  [1, 2, 3].copyWithin(0, 1, -1),
);
console.log(
  [1, 2, 3].fill(0),
  [1, 2, 3].fill(0, 1),
  [1, 2, 3].fill(0, 1, 2),
  [1, 2, 3].fill(0, -1),
  new Array(3).fill(),
  new Array(2).fill([]),
  Array.prototype.fill.call({ length: 2 }, 'x'),
);
console.log(
  [1, 2, 3].reverse(), [1, , 3, 4].reverse(), [1, 2, 3].toReversed(), [1, , 3].toReversed(), [1, 2, 3].with(1, 'x'),
  [1, 2, 3].with(-1, 'y'), [1, 2, 3, 4].toSpliced(1, 2, 'a'), [1, 2].toSpliced(), [1, , 3].toSpliced(0, 0),
);
for (const f of [
  () => [1].with(5, 0), () => [1].with(-2, 0), () => [].with(0, 0),
]) try { f(); } catch (e) { console.log(e.name, e.message); }
