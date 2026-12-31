// Symbol: creación, registro, descripción y conversiones.
const t = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', `${e.name}: ${e.message}`); }
};
const s = Symbol('uno');
console.log(
  typeof s, s.toString(), s.description, Symbol().description, Symbol('').description === '',
  Symbol(undefined).description,
);
console.log(
  Symbol('a') === Symbol('a'),
  Symbol.for('a') === Symbol.for('a'),
  Symbol.keyFor(Symbol.for('a')),
  Symbol.keyFor(s),
);
console.log(Symbol(1).description, Symbol(null).description, Symbol({}).description, Symbol([1, 2]).description);
t('new', () => new Symbol());
t('+', () => s + '');
t('plantilla', () => `${s}`);
t('número', () => +s);
t('resta', () => s - 1);
t('comparar', () => s < 1);
t('==', () => [s == s, s == Object(s), s === Object(s), s == 'uno'].join());
t('String()', () => String(s));
t('booleano', () => !!s + '' + !s);
t('concat', () => ''.concat(s));
t('join', () => [s].join());
t('JSON', () => JSON.stringify([s, { s, [s]: 1 }]));
t('Object()', () => typeof Object(s) + Object.prototype.toString.call(Object(s)));
t('Object(s).description', () => Object(s).description);
t('propiedades de un símbolo', () => { s.x = 1; return s.x; });
t('estricto', () => { 'use strict'; s.x = 1; });
t('keyFor de un texto', () => Symbol.keyFor('a'));
t('for de un símbolo', () => Symbol.for(s));
t('for()', () => Symbol.for().description);
t('valueOf de otro', () => Symbol.prototype.valueOf.call(1));
t('toString de otro', () => Symbol.prototype.toString.call({}));
t('description de otro', () => Object.getOwnPropertyDescriptor(Symbol.prototype, 'description').get.call('x'));
t('valueOf', () => Object(s).valueOf() === s);
t('toPrimitive', () => Symbol.prototype[Symbol.toPrimitive].call(Object(s), 'number') === s);
console.log(
  Symbol.length,
  Symbol.name,
  Symbol.prototype[Symbol.toStringTag],
  Symbol.prototype[Symbol.toPrimitive].name,
);
console.log(
  Object.getOwnPropertyNames(Symbol).filter(k => typeof Symbol[k] === 'symbol').sort().map(
    k => Symbol[k].toString(),
  ).join(' '),
);
const o = { [s]: 1, a: 2, [Symbol('dos')]: 3 };
console.log(Object.keys(o), Object.getOwnPropertySymbols(o).map(String), o[s], s in o, o);
for (const k in o) console.log(k);
console.log({ ...o }, Object.assign({}, o), JSON.stringify(o));
const { [s]: got, ...rest } = o; console.log(got, rest);
