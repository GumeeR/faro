const range = (a, b) => ({
  [Symbol.iterator]() {
    let i = a;
    return { next: () => i < b ? { value: i++, done: false } : { value: 'fin', done: true } };
  },
});
console.log(
  [...range(0, 3)],
  Math.max(...range(0, 5)),
  new Set(range(1, 3)),
  Array.from(range(0, 2)),
  new Map([...range(0, 2)].map(x => [x, x])),
);
const [a, ...b] = range(5, 9); console.log(a, b);
const it = [1, 2][Symbol.iterator]();
console.log(
  it.next(),
  it.next(),
  it.next(),
  it.next(),
  it[Symbol.iterator]() === it,
  Object.prototype.toString.call(it),
  it,
);
for (const [name, make] of Object.entries({
  array: () => [1][Symbol.iterator](),
  claves: () => [1].keys(),
  entradas: () => [1].entries(),
  map: () => new Map([[1, 2]]).entries(),
  set: () => new Set([1]).values(),
  texto: () => 'a'[Symbol.iterator](),
  generador: () => (function* () { yield 1; })(),
})) {
  const x = make(), proto = Object.getPrototypeOf(x);
  console.log(
    name,
    x[Symbol.toStringTag],
    Object.getOwnPropertyNames(proto),
    typeof x.next,
    x.next(),
    x.next(),
    x.next(),
    proto[Symbol.iterator] === Object.getPrototypeOf(Object.getPrototypeOf([][Symbol.iterator]()))[Symbol.iterator],
  );
}
const doubled = { from: [1, 2, 3], [Symbol.iterator]: function* () { for (const x of this.from) yield x * 2; } };
console.log([...doubled], [...doubled]);
const weird = { [Symbol.iterator]: () => ({ next: () => ({ done: 0, value: 'x' }), i: 0 }) };
let n = 0;
for (const x of weird) if (++n > 2) break;
console.log(n);
console.log([...{ [Symbol.iterator]: () => ({ i: 0, next() { return this.i++ < 2 ? {} : { done: 'sí' }; } }) }]);
for (const f of [
  () => [...5],
  () => [...null],
  () => [...undefined],
  () => new Map([1]),
  () => new Map(5),
  () => new Set(5),
  () => Math.max(...{}),
  () => { for (const x of {}); },
  () => { const [x] = {}; },
  () => Array.from({ [Symbol.iterator]: 5 }),
  () => [...{ [Symbol.iterator]() { } }],
  () => Object.fromEntries(5),
  () => new WeakSet([1]),
  () => [][Symbol.iterator]().next.call({}),
  () => new Map().entries().next.call([][Symbol.iterator]()),
  () => new (function () { }.bind())(...5),
  () => console.log(...5),
]) try { f(); console.log('ok'); } catch (e) { console.log(e.name, e.message); }
const arr = [1, 2, 3], live = arr[Symbol.iterator]();
live.next();
arr.length = 1;
console.log(live.next());
arr.push(5, 6);
console.log(live.next());
const grow = [1];
const g = grow[Symbol.iterator]();
g.next();
grow.push(2);
console.log(g.next(), g.next());
const m = new Map([[1, 'a'], [2, 'b'], [3, 'c']]), mi = m.keys();
mi.next();
m.delete(2);
m.set(4, 'd');
console.log(mi.next(), mi.next(), mi.next());
m.set(5);
console.log(mi.next());
Array.prototype[Symbol.iterator] = function* () { yield 'cambiado'; };
console.log([...[1, 2]].length, Math.max(...[1]), (([x]) => x)([1]), new Set([1]).size);
for (const x of [1, 2]) console.log(x);
delete Array.prototype[Symbol.iterator];
try { [...[1]]; } catch (e) { console.log(e.name, e.message); }
Array.prototype[Symbol.iterator] = Array.prototype.values;
console.log([...[1, 2]]);
const ap = Object.getPrototypeOf([][Symbol.iterator]()), next = ap.next;
ap.next = function () { const r = next.call(this); if (!r.done) r.value *= 10; return r; };
console.log([...[1, 2]], Array.from([3]));
for (const x of [4]) console.log(x);
const [p] = [5];
console.log(p);
ap.next = next;
console.log([...[1]]);
