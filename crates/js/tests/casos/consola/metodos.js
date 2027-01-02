// Node escribe los avisos y los errores aparte: aquí, todo seguido.
if (typeof process !== 'undefined') process.stderr.write = process.stdout.write.bind(process.stdout);

console.assert(true, 'no sale');
console.assert(1);
console.assert();
console.assert(false);
console.assert(false, 'por %s', 'esto', 1);
console.assert(false, { a: 1 }, 'x');
console.assert(0, 1, 2);
console.assert(null, '');

for (const nombre of [undefined, 'x', undefined, 'default', null, 3, { toString: () => 'x' }]) console.count(nombre);
console.countReset(); console.countReset('x');
console.count(); console.count('x'); console.count('100%d');

console.group('grupo %d', 1, { a: 1 });
console.log('dentro\nen dos líneas');
console.groupCollapsed();
console.warn('más', 'dentro');
console.info({ a: 'x'.repeat(50), b: [1, 2], c: 'y'.repeat(40) });
console.assert(false, 'con margen');
console.count();
console.groupEnd();
console.error('un paso atrás');
console.groupEnd(); console.groupEnd();
console.log('fuera');

const hondo = { a: { b: { c: { d: { e: 1 } } } } };
console.dir(hondo); console.dir(hondo, { depth: 0 }); console.dir(hondo, { depth: null }); console.dir([1, 2], { showHidden: true });
console.dir('texto'); console.dir(1); console.dir('%s', 2); console.dir();
console.dirxml({ a: 1 }, 2, 'x');

console.table([{ a: 1, b: 'x' }, { a: 2, c: true }, { b: null }]);
console.table([[1, 2], [3, 4, 5]]);
console.table({ uno: { v: 1 }, dos: { v: 2 }, 7: { v: 3 } });
console.table([1, 'dos', { z: 3 }, undefined, () => {}, null]);
console.table([{ a: 1, b: 2 }, { b: 3 }], ['b', 'no']);
console.table([{ 2: 'dos', b: 'be', 1: 'uno' }]);
console.table(new Map([['a', 1], [{ k: 1 }, { q: 2 }]]));
console.table(new Set([1, 'dos', [3]]));
console.table([]); console.table({});
console.table(5); console.table('texto', ['x']); console.table(null); console.table();
console.table([{ n: { m: { o: 1 } } }, { n: { a: 1, b: 2, c: 3 } }, { n: [1, 2] }, { n: '日本語' }, { n: 'é' }]);
console.table([{ get a() { return 'leído'; } }, Object.create({ heredada: 1 }, { propia: { value: 2, enumerable: true } })]);

(function primera() { (function segunda() { console.trace('mira %s', 'esto', 1); console.trace(); })(); })();

console.profile('p'); console.profileEnd('p'); console.timeStamp('t');
console.log(Object.prototype.toString.call(console), Object.getPrototypeOf(console) === Object.prototype, Reflect.ownKeys(Object.getPrototypeOf(console)).length);
const { log } = console;
log('suelto', log.name, log.length, console.table.length, console.groupEnd('x'));
const faltan = ['debug', 'error', 'info', 'log', 'warn', 'dir', 'dirxml', 'table', 'trace', 'group', 'groupCollapsed', 'groupEnd', 'clear', 'count', 'countReset', 'assert', 'time', 'timeLog', 'timeEnd']
  .filter((k) => { const p = Object.getOwnPropertyDescriptor(console, k); return !(typeof p?.value === 'function' && p.enumerable && p.writable && p.configurable && p.value.name === k); });
console.log(faltan);
