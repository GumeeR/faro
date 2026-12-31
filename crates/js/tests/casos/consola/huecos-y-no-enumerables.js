// Un array con huecos se enseña a partir de sus claves enumerables: las demás cuentan como huecos, y hay que contar como Node.
const d = (a, i, v, e = false) => Object.defineProperty(a, i, { value: v, configurable: true, writable: true, enumerable: e });
const g = (a, i, e = false) => Object.defineProperty(a, i, { get() { return 1; }, configurable: true, enumerable: e });
console.log(d(Array(3), '2', 'x'), d(Array(3), '2', 'x', true), g(Array(3), 2), g(Array(3), 2, true));
console.log(d([1, 2, 3], 1, 'x'), d([1, , 3], 1, 'x'), d([1, , 3], 0, 'x'), d([1, , 3, 4], 2, 'x'));
console.log(d([1, 2, , 4, 5], 0, 'x'), d([1, 2, , 4, 5], 1, 'x'), d(d([1, 2, , 4, 5], 1, 'x'), 0, 'y'), d([1, 2, , 4, 5, , 7], 3, 'x'));
console.log(d([1, 2, , 4, 5], 4, 'x'), d([, , 1], 1, 'x'), d([, , 1, , ,], 4, 'x'));
const e1 = [1, , 3]; e1.k = 5; console.log(e1, d(e1, 'z', 1), d(e1, 0, 1));
const e2 = d([1, 2, , 4, 5, 6, 7, 8], 0, 1); e2.x = 1; e2.y = 2; console.log(e2);
const e3 = d(d([1, 2, 3, , 5], 0, 1), 1, 1); console.log(e3); e3.w = 1; console.log(e3);
const long = Array(300).fill(1); delete long[5]; d(long, 7, 1); d(long, 2, 1); console.log(long);
const holes = []; for (let i = 0; i < 210; i++) holes[i * 2] = i; console.log(holes); d(holes, 4, 0); console.log(holes);
console.log(Object.assign([, 'a'], { b: 1 }), [, ], [, , ], [undefined, , null]);
class S extends Array { } const s = new S(3); s[1] = 1; console.log(s, d(s, 2, 1));
const f = Object.freeze([1, , 2]); console.log(f); const n = [1, , 2]; Object.setPrototypeOf(n, null); console.log(n);
