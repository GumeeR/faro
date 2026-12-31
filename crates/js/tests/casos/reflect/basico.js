// Cada función de Reflect: qué devuelve y con qué falla.
const t = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', `${e.name}: ${e.message}`); }
};
console.log(Reflect.ownKeys(Reflect).map(String).sort().join());
console.log(Object.prototype.toString.call(Reflect), typeof Reflect);
t('new Reflect', () => new Reflect());
for (const name of [
  'get', 'has', 'ownKeys', 'getPrototypeOf', 'isExtensible', 'preventExtensions', 'defineProperty', 'deleteProperty',
  'getOwnPropertyDescriptor', 'set', 'setPrototypeOf', 'apply', 'construct',
]) {
  t(name + '(1)', () => Reflect[name](1));
  console.log(name, Reflect[name].length);
}
const o = { a: 1, get b() { return this.c; }, c: 2 };
t('get', () => Reflect.get(o, 'a'));
t('get con receptor', () => Reflect.get(o, 'b', { c: 'otro' }));
t('get con índice', () => Reflect.get(['x', 'y'], 1));
t('get de nada', () => Reflect.get(o, 'zz'));
t('has', () => [Reflect.has(o, 'a'), Reflect.has(o, 'toString'), Reflect.has(o, 'zz')].join());
t('ownKeys', () => Reflect.ownKeys({ z: 1, 2: 1, 1: 1, [Symbol.iterator]: 1, a: 1 }).map(String).join());
t('ownKeys de array', () => Reflect.ownKeys([1, , 3]).join());
t('ownKeys de función', () => Reflect.ownKeys(function f(a) { }).join());
t('ownKeys de clase', () => Reflect.ownKeys(class { static x = 1; static m() { } }).join());
t('ownKeys de texto', () => Reflect.ownKeys(new String('ab')).join());
t('getPrototypeOf', () => Reflect.getPrototypeOf([]) === Array.prototype);
t('setPrototypeOf', () => Reflect.setPrototypeOf({}, null));
t('setPrototypeOf en ciclo', () => { const a = {}, b = Object.create(a); return Reflect.setPrototypeOf(a, b); });
t('setPrototypeOf en uno cerrado', () => Reflect.setPrototypeOf(Object.freeze({}), null));
t('setPrototypeOf con el mismo', () => Reflect.setPrototypeOf(Object.freeze({}), Object.prototype));
t('setPrototypeOf(…, 1)', () => Reflect.setPrototypeOf({}, 1));
t('isExtensible', () => [Reflect.isExtensible({}), Reflect.isExtensible(Object.seal({}))].join());
t('preventExtensions', () => { const x = {}; return [Reflect.preventExtensions(x), Reflect.isExtensible(x)].join(); });
t('defineProperty', () => [
  Reflect.defineProperty({}, 'a', { value: 1 }),
  Reflect.defineProperty(Object.freeze({}), 'a', { value: 1 }),
].join());
t('defineProperty mal', () => Reflect.defineProperty({}, 'a', { get() { }, value: 1 }));
t('defineProperty sin descriptor', () => Reflect.defineProperty({}, 'a'));
t('deleteProperty', () => [
  Reflect.deleteProperty({ a: 1 }, 'a'),
  Reflect.deleteProperty(Object.freeze({ a: 1 }), 'a'),
  Reflect.deleteProperty({}, 'zz'),
].join());
t('getOwnPropertyDescriptor', () => JSON.stringify(Reflect.getOwnPropertyDescriptor({ a: 1 }, 'a')));
t('getOwnPropertyDescriptor de nada', () => Reflect.getOwnPropertyDescriptor({}, 'a'));
t('apply', () => Reflect.apply(function (...a) {
  return this.k + a.join();
}, { k: 'yo:' }, { length: 3, 0: 'a', 2: 'c' }));
t('apply sin lista', () => Reflect.apply(Math.max, null));
t('apply con número', () => Reflect.apply(Math.max, null, 1));
t('apply de nada', () => Reflect.apply({}, null, []));
t('construct', () => JSON.stringify(Reflect.construct(Array, [2, 3])));
t('construct de una flecha', () => Reflect.construct(() => { }, []));
t('construct con newTarget malo', () => Reflect.construct(Array, [], () => { }));
t('construct sin lista', () => Reflect.construct(Array, undefined));
t('construct con otro', () => {
  class A { }
  const x = Reflect.construct(Map, [], A);
  return [x instanceof A, x instanceof Map, Map.prototype.set.call(x, 1, 2).constructor === A].join();
});
