// Object.groupBy, Map.groupBy, assign, fromEntries y las copias: orden, getters, símbolos y errores.
const attempt = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', e.name + ':', e.message); }
};
const words = ['uno', 'dos', 'tres', 'cuatro', 'cinco', 'seis'];
attempt('groupBy', () => Object.groupBy(words, w => w.length));
attempt('groupBy con índices', () => Object.groupBy(words, (w, i) => (i % 2 ? 'impar' : 'par')));
attempt('groupBy sin prototipo', () => Object.getPrototypeOf(Object.groupBy([], x => x)));
attempt('groupBy con claves raras', () => Object.groupBy([1, 2, 3], x => [null, undefined, '__proto__'][x - 1]));
attempt('groupBy con símbolos', () => Reflect.ownKeys(Object.groupBy('ab', c => Symbol(c))).length);
attempt('Map.groupBy', () => Map.groupBy([0, -0, NaN, 1, '1', NaN], x => x));
attempt('Map.groupBy de un Set', () => Map.groupBy(new Set(words), w => w[0]).get('c'));
attempt('sin función', () => Object.groupBy([]));
attempt('sin iterable', () => Map.groupBy(5, x => x));
attempt('la función falla y cierra', () => {
  const it = {
    [Symbol.iterator]() { return this; },
    next: () => ({ value: 1, done: false }),
    return() { console.log('  cerrado'); return {}; },
  };
  return Object.groupBy(it, () => { throw new Error('no'); });
});

const sym = Symbol('s'), log = [];
const source = Object.defineProperties({ get a() { log.push('lee a'); return 1; }, b: 2, [sym]: 3 }, {
  hidden: { value: 4 },
  late: { get() { log.push('lee late'); return 5; }, enumerable: true },
});
const target = { set b(v) { log.push('pone b=' + v); }, a: 0 };
attempt('assign', () => [Object.assign(target, null, source, undefined, 'xy', 5, [9]), log.join('; ')]);
attempt('assign a un primitivo', () => [typeof Object.assign(5, { x: 1 }), Object.assign('ab', { x: 1 }).x]);
attempt('assign a null', () => Object.assign(null, {}));
attempt('assign a uno congelado', () => Object.assign(Object.freeze({ a: 1 }), { a: 2 }));
attempt('assign sobre un índice de texto', () => Object.assign('ab', [1]));
attempt('assign que se para a mitad', () => {
  const partial = {};
  try { Object.assign(partial, { a: 1, get b() { throw new Error('no'); }, c: 3 }); } catch {}
  return partial;
});
attempt('assign que borra a mitad', () => {
  const from = { get a() { delete this.b; return 1; }, b: 2, c: 3 };
  return Object.assign({}, from);
});
attempt('propagar', () => {
  log.length = 0;
  return [{ ...source, ...'hi', ...null, ...[7], ...5, z: 1 }, log.join('; ')];
});
attempt('propagar no llama a setters', () => Object.getOwnPropertyDescriptor({
  set x(v) { throw new Error('no'); },
  ...{ x: 1 },
}, 'x'));
attempt('propagar un proxy', () => {
  const seen = [];
  const p = new Proxy({ a: 1, b: 2 }, {
    ownKeys(t) { seen.push('ownKeys'); return Reflect.ownKeys(t); },
    getOwnPropertyDescriptor(t, k) { seen.push('desc ' + k); return Reflect.getOwnPropertyDescriptor(t, k); },
    get(t, k) { seen.push('get ' + k); return t[k]; },
  });
  return [{ ...p }, seen.join(' ')];
});

attempt('fromEntries', () => Object.fromEntries([
  ['a', 1], ['b', 2], ['a', 3], [1, 'uno'], [sym, 's'], [null, 'nulo'], { 0: 'como', 1: 'un par' },
]));
attempt('fromEntries de un Map', () => Object.fromEntries(new Map([['x', new Map()]])));
attempt('fromEntries define', () => Object.fromEntries([['__proto__', 5]]));
attempt('fromEntries mal', () => Object.fromEntries([1]));
attempt('fromEntries de textos', () => Object.fromEntries(['ab']));
attempt('fromEntries de textos en objeto', () => Object.fromEntries([new String('ab')]));
attempt('entries y values', () => [
  Object.entries('ab'), Object.values('ab'), Object.entries([, 'x']), Object.entries(5),
  Object.values({ [sym]: 1, a: 2 }),
]);
attempt('entries que cambia', () => {
  const o = { get a() { this.c = 3; delete this.b; return 1; }, b: 2 };
  return [Object.entries(o), Object.keys(o)];
});
attempt(
  'getOwnPropertyDescriptors',
  () => Object.create(Object.getPrototypeOf(source), Object.getOwnPropertyDescriptors(source)).late,
);
attempt('hasOwn', () => [
  Object.hasOwn([1], 0),
  Object.hasOwn('ab', 'length'),
  Object.hasOwn({ __proto__: { x: 1 } }, 'x'),
  Object.hasOwn(source, sym),
]);
attempt('hasOwn de null', () => Object.hasOwn(null, 'x'));
attempt('is', () => [Object.is(NaN, NaN), Object.is(0, -0), Object.is('a', 'a'), Object.is({}, {}), Object.is()]);
