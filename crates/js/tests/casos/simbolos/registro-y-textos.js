// Symbol.for, keyFor, description y las conversiones que un símbolo permite y las que no.
const attempt = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', e.name + ':', e.message); }
};
const own = Symbol('propio'), shared = Symbol.for('común'), none = Symbol(), empty = Symbol('');
console.log(
  Symbol.for('común') === shared,
  Symbol.for('propio') === own,
  Symbol('x') === Symbol('x'),
  Symbol.for() === Symbol.for('undefined'),
  Symbol.for(null).description,
);
console.log(Symbol.keyFor(shared), Symbol.keyFor(own), Symbol.keyFor(Symbol.iterator), Symbol.keyFor(Symbol.for('')));
console.log([own, shared, none, empty].map(s => [
  String(s), s.toString(), s.description, Object(s).description, typeof s, typeof Object(s),
]));
attempt('keyFor de un texto', () => Symbol.keyFor('x'));
attempt('new', () => new Symbol());
attempt('sumar un texto', () => own + '');
attempt('plantilla', () => `${own}`);
attempt('concat', () => 'a'.concat(own));
attempt('join', () => [own].join());
attempt('a número', () => +own);
attempt('Number()', () => Number(own));
attempt('comparar', () => own < 1);
attempt('igual a un número', () => [
  own == 1, own == 'Symbol(propio)', own == own, own == Object(own), Object(own) == own, Object(own) == Object(own),
  own === Object(own),
]);
attempt('a booleano', () => [!!own, !own, own ? 1 : 2, own && 'sí', own ?? 'no']);
attempt('a BigInt', () => BigInt(own));
attempt('isNaN', () => isNaN(own));
attempt('Number.isNaN', () => Number.isNaN(own));
attempt('Math', () => Math.abs(own));
attempt('Object.is', () => [Object.is(own, own), Object.is(own, Symbol('propio'))]);
attempt('JSON', () => [JSON.stringify(own), JSON.stringify([own]), JSON.stringify({ a: own, [own]: 1 })]);
attempt('valueOf', () => [
  own.valueOf() === own,
  Object(own).valueOf() === own,
  own[Symbol.toPrimitive]() === own,
  Object(own)[Symbol.toPrimitive]('number') === own,
]);
attempt('toString de otro', () => Symbol.prototype.toString.call('x'));
attempt('description de otro', () => Object.getOwnPropertyDescriptor(Symbol.prototype, 'description').get.call({}));
attempt('toString heredado', () => Object.create(Object(own)).toString());
attempt('poner una propiedad', () => { own.x = 1; return own.x; });
attempt('poner una propiedad en estricto', () => { 'use strict'; own.x = 1; });
const object = { [own]: 1, [shared]: 2, [none]: 3, text: 4, [Symbol.toStringTag]: 'Mío' };
console.log(
  object,
  Object.getOwnPropertySymbols(object).length,
  Object.keys(object),
  String(object),
  own in object,
  delete object[none],
  Object.getOwnPropertySymbols(object).length,
);
console.log(
  Object.entries(Object.getOwnPropertyDescriptors(object)).length,
  Reflect.ownKeys(object),
  { ...object }[own],
  Object.assign({}, object)[shared],
);
for (const key in object) console.log(key);
const f = { [own]() {}, get [shared]() { return 1; }, [none]: () => {}, [empty]: class {}, *[Symbol('gen')]() {} };
console.log(
  f[own].name,
  Object.getOwnPropertyDescriptor(f, shared).get.name,
  JSON.stringify(f[none].name),
  JSON.stringify(f[empty].name),
  Reflect.ownKeys(f).at(-1).description,
);
class Money {
  constructor(amount) { this.amount = amount; }
  [Symbol.toPrimitive](hint) {
    return hint === 'number' ? this.amount : hint === 'string' ? this.amount + ' €' : 'por defecto';
  }
}
const m = new Money(5);
console.log(+m, `${m}`, m + '', m * 2, m == 'por defecto', [m] + '', { [m]: 1 }, m > 4);
for (const bad of [5, 'x', {}]) attempt('toPrimitive ' + typeof bad, () => +{ [Symbol.toPrimitive]: bad });
attempt('toPrimitive que da un objeto', () => +{ [Symbol.toPrimitive]: () => ({}) });
attempt('toPrimitive null', () => +{ [Symbol.toPrimitive]: null, valueOf: () => 7 });
attempt('sin nada que valga', () => +{ valueOf: () => ({}), toString: () => [] });
