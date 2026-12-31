// Cuándo parte en líneas un objeto y cómo agrupa los elementos de un array.
for (const n of [
  1, 3, 5, 6, 7, 8, 12, 16, 17, 20, 25, 26, 27, 50,
]) console.log(Array.from({ length: n }, (_, i) => 'v'.repeat(1 + i % 7)));
for (const n of [60, 65, 68, 70, 71, 72, 73, 74, 75, 76, 80]) {
  console.log({ a: 'x'.repeat(n) });
  console.log({ a: 1, b: 'x'.repeat(n - 10) });
  console.log(['x'.repeat(n)]);
  console.log({ clave: ['x'.repeat(n - 20), 'y'] });
}
console.log({ a: 1, b: 2, c: 3, d: 4, e: 5, f: 6, g: 7 });
console.log({ a: 'aaaaaaaaaa', b: 'bbbbbbbbbbbb', c: 'cccccccccccccc', d: 'dddddddddddddd', e: 1 });
console.log({ uno: { dos: { tres: 3 } }, cuatro: [1, 2, 3], cinco: 'cinco' });
console.log({ uno: { dos: { tres: { cuatro: 4 } } } });
console.log([{ id: 1, name: 'uno' }, { id: 2, name: 'dos' }, { id: 3, name: 'tres' }]);
console.log([{ id: 1, name: 'uno', tags: ['a', 'b'] }, { id: 2, name: 'dos', tags: [] }]);
console.log([[1, 2, [3, 4, [5, [6]]]], { a: { b: { c: { d: 1 } } } }]);
console.log(Array.from({ length: 10 }, (_, i) => [i, i * i]));
console.log(Array.from({ length: 30 }, (_, i) => i / 3));
console.log(Array.from({ length: 30 }, (_, i) => ({ i })));
console.log(Array.from({ length: 12 }, (_, i) => (i % 2 ? 'texto' : i)));
console.log([1.5, 22.25, 333.125, 4444, 55555, 666666, 7777777, 8]);
console.log(['a', 'b', 'c', 'd', 'e', 'f', { x: 1 }]);
console.log([1, 2, 3, 4, 5, 6, 7, [1, 2]]);
console.log(new Map([['a', { x: 1 }], ['b', [1, 2, 3]], [{ k: 1 }, 'v']]));
console.log(new Map(Array.from({ length: 10 }, (_, i) => ['clave' + i, 'valor' + i])));
console.log(new Set(Array.from({ length: 120 }, (_, i) => i)));
console.log({ m: new Map([[1, new Map([[2, new Map([[3, new Map()]])]])]]) });
console.log({ s: new Set(['x'.repeat(40), 'y'.repeat(40)]) });
console.log([['a'.repeat(30), 'b'.repeat(30)], ['c'.repeat(30)]]);
console.log([undefined, null, NaN, -0, 0, 1, 2, 3]);
console.log(Object.fromEntries(Array.from({ length: 30 }, (_, i) => ['k' + i, i])));
console.log({
  f() { }, g: () => { }, h: class { }, get i() { return 1; }, set i(v) { }, get j() { return 1; }, set k(v) { },
});
console.log(Object.assign(Array.from({ length: 7 }, (_, i) => i), { extra: 'propiedad', otra: [1] }));
console.log([['x', 1], ['y', 2]].map(([k, v]) => ({ [k]: v })));
console.log('ñandú'.split(''), ['日本語', '中文', '한국어', 'ab', 'c', 'd', 'e']);
console.log(['😀', '😀😀', 'e\u0301', 'á', 'b', 'c', 'd', 'e']);
