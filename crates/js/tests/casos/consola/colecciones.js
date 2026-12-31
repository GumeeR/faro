// Mapas, conjuntos y lo que se guarda en ellos.
console.log(new Map(), new Set(), [new Map(), new Set()], { m: new Map(), s: new Set() });
console.log(new Map([['a', 1], [{ k: 1 }, [1, 2]], [null, undefined], [NaN, -0]]));
console.log(new Set(['a', 1, { x: 1 }, [1], null, undefined, Symbol('s'), 5n]));
console.log(new Map([['deep', new Map([['deeper', new Map([['deepest', new Map([['x', 1]])]])]])]]));
console.log(new Set([new Set([new Set([new Set([1])])])]));
console.log(new Map(Array.from({ length: 120 }, (_, i) => [i, i * i])));
console.log(new Set(Array.from({ length: 105 }, (_, i) => i)));
console.log(Object.assign(new Map([[1, 2]]), { extra: true }), Object.assign(new Set([1]), { extra: true }));
class Registry extends Map { label = 'x'; }
class Bag extends Set { get size() { return 99; } }
console.log(new Registry([['k', 'v']]), new Bag([1, 2]));
console.log(new Map([[1, 2]]).entries(), new Map([[1, 2]]).keys(), new Map([[1, { a: { b: { c: 1 } } }]]).values());
console.log(new Set([1, 2]).values(), new Set(['x']).entries(), new Map()[Symbol.iterator](), new Set().keys());
const it = new Map([[1, 'a'], [2, 'b'], [3, 'c']]).entries();
it.next();
console.log(it, [...it], it);
console.log([1, 2, 3].values(), 'abc'[Symbol.iterator](), [].entries(), [1].values().map(x => x));
console.log(new WeakMap(), new WeakSet(), new WeakRef({ a: 1 }), [new WeakMap()]);
const m = new Map();
m.set('self', m).set(m, 'yo');
console.log(m);
const s = new Set();
s.add(s).add([s]);
console.log(s);
console.log(new Map([
  ['una clave bastante larga para la línea', 'un valor bastante largo para la línea'],
  ['otra', 'más'],
]));
console.log({ map: new Map([['a', { b: { c: { d: 1 } } }]]), set: new Set([[1, [2, [3, [4]]]]]) });
console.log(Object.create(Map.prototype), Object.create(new Map([[1, 2]])), Object.setPrototypeOf(new Set([1]), null));
console.log([
  new Map([[1, 2]]), new Set([1, 2, 3]),
], [[new Map([[1, 2]])]], [[[new Map([[1, 2]])]]], [[[[new Map([[1, 2]])]]]]);
