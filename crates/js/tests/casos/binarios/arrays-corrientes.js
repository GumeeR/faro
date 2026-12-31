const t = f => { try { return f(); } catch (e) { return e.name + ': ' + e.message; } };
const A = Array.prototype, mk = () => new Uint8Array([5, 1, 4, 2]);
const calls = { at: [1], concat: [[9], mk()], copyWithin: [0, 2], fill: [7, 1, 3], find: [x => x < 3], findIndex: [x => x < 3], findLast: [x => x < 3], findLastIndex: [x => x > 4], lastIndexOf: [4], pop: [], push: [1], reverse: [], shift: [], unshift: [1], unshift0: [], slice: [1, 3], sort: [], sort2: [(a, b) => b - a], splice: [1, 1], splice2: [1, 1, 8], includes: [2], indexOf: [2], join: ['-'], keys: [], entries: [], values: [], forEach: [x => x], filter: [x => x > 1], flat: [], flatMap: [x => [x, x]], map: [x => x * 100], every: [x => x], some: [x => x > 9], reduce: [(a, b) => a + b], reduceRight: [(a, b) => a + '' + b], toReversed: [], toSorted: [], toSpliced: [1, 2, 300], with: [0, 300], toLocaleString: [], toString: [] };
for (const [name, args] of Object.entries(calls)) {
  const a = mk(), r = t(() => A[name.endsWith('0') || name.endsWith('2') ? name.slice(0, -1) : name].apply(a, args));
  console.log(name, typeof r?.next === 'function' ? [...r] : r, a.join());
}
console.log(Array.from(mk()), Array.from(mk(), x => x * 2), [...mk()], [].concat(mk()), [].concat(...[mk()]), Array.isArray(mk()), [mk(), [1]].flat(), Array.of(...mk()));
{ const a = mk(); a[Symbol.isConcatSpreadable] = true; console.log([0].concat(a)); }
console.log(JSON.stringify(mk()), JSON.stringify([mk()]), JSON.stringify(new Float64Array([0.5, NaN, -0])), t(() => JSON.stringify(new BigInt64Array(1))), JSON.stringify(new ArrayBuffer(2)), JSON.stringify(new DataView(new ArrayBuffer(2))), JSON.stringify(new Uint8Array(0)), JSON.stringify(mk(), null, 1), JSON.stringify(mk(), ['0', '2']));
console.log(mk() + '', `${mk()}`, mk() == '5,1,4,2', +new Uint8Array([7]), mk() + 1, new Map([mk()]), new Set(mk()), new Map(Object.entries(mk())), Object.fromEntries([mk()]), Object.groupBy(mk(), x => x % 2 ? 'impar' : 'par'));
console.log(Math.min(...mk()), Promise.all(mk()) instanceof Promise, Reflect.apply(Math.max, null, mk()), new Array(...mk()), Function.prototype.apply.call(String.fromCharCode, null, new Uint8Array([65, 66])));
Promise.all(mk()).then(v => console.log(v)); Array.fromAsync(mk()).then(v => console.log(v));
const p = new Uint8Array([1, 2, 3]); Object.defineProperty(p, 'length', { value: 2 });
console.log(p.length, p.map(x => x), A.map.call(p, x => x), [...p], Array.from(p), Array.from(Object.assign(p, { [Symbol.iterator]: undefined })), p);
