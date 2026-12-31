// Los métodos de Iterator.prototype: cuándo piden, cuándo cierran y qué comprueban.
const source = (limit = 5) => ({
  n: 0,
  __proto__: Iterator.prototype,
  get next() { console.log('  lee next'); return () => ({ value: this.n, done: this.n++ >= limit }); },
  return() { console.log('  cierra en', this.n); return {}; },
});
const attempt = (name, f) => { try { console.log(name, f()); } catch (e) { console.log(name, '!', String(e)); } };

attempt('map', () => [...source(3).map((x, i) => x * 10 + i)]);
attempt('filter', () => [...source().filter((x, i) => i % 2)]);
attempt('take', () => [...source().take(2)]);
attempt('take 0', () => [...source().take(0)]);
attempt('take de más', () => [...source(2).take(10)]);
attempt('drop', () => [...source().drop(3)]);
attempt('drop de más', () => [...source(2).drop(10)]);
attempt('flatMap', () => [...source(3).flatMap(x => [x, [x]])]);
attempt('flatMap con texto', () => [...source(3).flatMap(x => 'ab')]);
attempt('flatMap con String', () => [...source(2).flatMap(x => new String('ab'))]);
attempt('reduce', () => source().reduce((a, b) => a + b));
attempt('reduce con inicial', () => source().reduce((a, b, i) => a + b + i, 'x'));
attempt('reduce vacío', () => source(0).reduce((a, b) => a + b));
attempt('some', () => source().some(x => x === 2));
attempt('every', () => source().every(x => x < 2));
attempt('find', () => source().find(x => x === 3));
attempt('find sin suerte', () => source().find(x => x === 30));
attempt('toArray', () => source().toArray());
attempt('forEach', () => source(2).forEach((x, i) => console.log('  visto', x, i)));

for (const bad of [NaN, -1, 'x', undefined, Infinity, 1.9, null, 2n]) {
  attempt(`take(${typeof bad} ${String(bad)})`, () => [...source(3).take(bad)]);
}
attempt('drop(NaN)', () => source().drop(NaN));
attempt('map sin función', () => source().map(5));
attempt('map que falla', () => [...source().map(() => { throw new Error('función'); })]);
attempt('some que falla', () => source().some(() => { throw new Error('función'); }));
attempt('receptor que no es un objeto', () => Iterator.prototype.map.call(5, x => x));
attempt('receptor sin next', () => Iterator.prototype.map.call({}, x => x).next());

const lazy = source().map(x => { console.log('  calcula', x); return x; });
console.log('creado');
console.log(lazy.next(), lazy.return(), lazy.next(), lazy.return());
const untouched = source().filter(Boolean);
console.log(untouched.return(), untouched.next());
const chain = source(100).filter(x => x % 2).map(x => x * x).drop(1).take(3);
console.log([...chain], Object.prototype.toString.call(chain), typeof chain.throw);
console.log(Object.getPrototypeOf(chain) === Object.getPrototypeOf(source().take(1)));

// Un ayudante no se puede usar mientras está calculando.
let self;
const reentrant = source(3).map(() => self.next());
self = reentrant;
attempt('reentrar', () => reentrant.next());

const wrapped = Iterator.from({ next() { return { value: 1, done: false }; } });
console.log(wrapped instanceof Iterator, wrapped.take(2).toArray(), wrapped.return());
console.log(Iterator.from([1, 2]).toArray(), Iterator.from('ab').toArray(), Iterator.from(new Map([[1, 2]])).toArray());
for (const bad of [5, null, undefined, {}, Symbol()]) attempt('Iterator.from', () => Iterator.from(bad).next());
attempt('Iterator', () => new Iterator());
class Own extends Iterator { next() { return { value: 1, done: true }; } }
console.log(new Own() instanceof Iterator, new Own().toArray(), Own.name);
