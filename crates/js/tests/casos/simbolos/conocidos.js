// Los símbolos con los que el lenguaje pregunta cosas a los objetos.
const t = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', `${e.name}: ${e.message}`); }
};
class Even { static [Symbol.hasInstance](n) { return n % 2 === 0; } }
t('hasInstance', () => [2 instanceof Even, 3 instanceof Even].join());
t('hasInstance de Function', () => Function.prototype[Symbol.hasInstance].call(Array, []));
t('hasInstance que no es función', () => 1 instanceof { [Symbol.hasInstance]: 1 });
t('sin hasInstance', () => 1 instanceof {});
t('hasInstance null', () => {
  const f = function () { };
  Object.defineProperty(f, Symbol.hasInstance, { value: null });
  return new f() instanceof f;
});
const money = {
  [Symbol.toPrimitive](hint) { return hint === 'number' ? 42 : hint === 'string' ? 'texto' : 'por defecto'; },
};
t('toPrimitive', () => [
  +money, `${money}`, money + '', money * 2, money < 50, money == 'por defecto', [1][money], new Array(money).length,
].join());
t('toPrimitive que devuelve un objeto', () => +{ [Symbol.toPrimitive]: () => ({}) });
t('toPrimitive que no es función', () => +{ [Symbol.toPrimitive]: 1 });
t('toPrimitive undefined', () => +{ [Symbol.toPrimitive]: undefined, valueOf: () => 7 });
t('orden valueOf y toString', () => {
  const log = [];
  const o = { valueOf() { log.push('v'); return {}; }, toString() { log.push('t'); return '1'; } };
  +o;
  `${o}`;
  o + '';
  return log.join('');
});
t('ninguno sirve', () => +{ valueOf: () => ({}), toString: () => ({}) });
t('toStringTag', () => [
  String({ [Symbol.toStringTag]: 'Mío' }),
  String({ [Symbol.toStringTag]: 1 }),
  Object.prototype.toString.call(class { static [Symbol.toStringTag] = 'Clase'; }),
].join());
t('toStringTag de los predefinidos', () => [
  Math, JSON, Reflect, new Map(), new Set(), Promise.resolve(), Symbol(), 1n, (function* () { })(), async () => { },
  function* () { }, [][Symbol.iterator](), new WeakMap(),
].map(x => Object.prototype.toString.call(x)).join());
t('isConcatSpreadable', () => JSON.stringify([
  [1].concat({ length: 2, 0: 'a', 1: 'b', [Symbol.isConcatSpreadable]: true }),
  [1].concat(Object.assign([2, 3], { [Symbol.isConcatSpreadable]: false })),
]));
t('unscopables', () => {
  const o = { x: 1, y: 2, [Symbol.unscopables]: { x: true } };
  var x = 'fuera';
  with (o) return [x, y].join();
});
t('unscopables de Array', () => Object.keys(Array.prototype[Symbol.unscopables]).join());
t('unscopables de Array sin prototipo', () => Object.getPrototypeOf(Array.prototype[Symbol.unscopables]));
class List extends Array { static get [Symbol.species]() { return Array; } }
t('species', () => [
  new List(1, 2, 3).map(x => x) instanceof List,
  new List(1, 2, 3).map(x => x).constructor.name,
].join());
t('species por defecto', () => [Array, Map, Set, Promise].map(C => C[Symbol.species] === C).join());
t('species null', () => {
  class L extends Array { }
  L.prototype.constructor = { [Symbol.species]: null };
  return new L(1, 2).slice().constructor === Array;
});
t('species que no es constructor', () => {
  const a = [1];
  a.constructor = { [Symbol.species]: 1 };
  return a.map(x => x);
});
t('constructor que no es objeto', () => { const a = [1]; a.constructor = 1; return a.map(x => x); });
t('iterator', () => [...{ *[Symbol.iterator]() { yield 1; yield 2; } }].join());
t('match, replace, search y split', () => {
  const rx = {
    [Symbol.match]: s => 'm' + s,
    [Symbol.replace]: (s, r) => 'r' + s + r,
    [Symbol.search]: s => 's' + s,
    [Symbol.split]: (s, n) => 'p' + s + n,
    [Symbol.matchAll]: s => 'a' + s,
    flags: 'g',
  };
  return ['x'.match(rx), 'x'.replace(rx, 'y'), 'x'.search(rx), 'x'.split(rx, 3), 'x'.replaceAll(rx, 'z')].join();
});
t('includes con algo que parece una expresión regular', () => 'x'.includes({ [Symbol.match]: true }));
t('includes con match falso', () => '[object Object]'.includes({ [Symbol.match]: false }));
t('son fijos', () => { 'use strict'; Symbol.iterator = 1; });
t('descriptor', () => JSON.stringify(Object.getOwnPropertyDescriptor(Symbol, 'iterator')));
