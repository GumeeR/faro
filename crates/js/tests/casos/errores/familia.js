// Los constructores de error: propiedades, prototipos, causa y texto.
const t = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', `${e.name}: ${e.message}`); }
};
const kinds = [Error, EvalError, RangeError, ReferenceError, SyntaxError, TypeError, URIError];
for (const E of kinds) {
  const e = new E('mensaje'), called = E('sin new');
  console.log(
    E.name,
    E.length,
    e instanceof E,
    e instanceof Error,
    called instanceof E,
    String(e),
    Object.getPrototypeOf(E) === (E === Error ? Function.prototype : Error),
    Object.getPrototypeOf(E.prototype) === (E === Error ? Object.prototype : Error.prototype),
  );
  console.log(
    JSON.stringify(Object.getOwnPropertyDescriptor(e, 'message')),
    Object.keys(e).length,
    E.prototype.name,
    JSON.stringify(E.prototype.message),
    Object.hasOwn(E.prototype, 'toString'),
    Object.prototype.toString.call(e),
  );
}
t('sin mensaje', () => [Object.hasOwn(new Error(), 'message'), new Error().message === '', String(new Error())].join());
t('mensaje undefined', () => Object.hasOwn(new Error(undefined), 'message'));
t('mensaje null', () => String(new Error(null)));
t('mensaje objeto', () => String(new Error({ toString: () => 'convertido' })));
t('mensaje símbolo', () => new Error(Symbol('s')));
t('causa', () => {
  const e = new Error('a', { cause: 0 });
  return [e.cause, Object.hasOwn(e, 'cause'), Object.getOwnPropertyDescriptor(e, 'cause').enumerable].join();
});
t('causa undefined', () => Object.hasOwn(new Error('a', { cause: undefined }), 'cause'));
t('sin causa', () => [
  Object.hasOwn(new Error('a', {}), 'cause'),
  Object.hasOwn(new Error('a', 5), 'cause'),
  Object.hasOwn(new Error('a', null), 'cause'),
].join());
t('causa heredada', () => new Error('a', Object.create({ cause: 'del prototipo' })).cause);
t('causa con acceso', () => new Error('a', { get cause() { throw new RangeError('al leer'); } }));
t('causa con proxy', () => {
  const log = [];
  new Error('a', new Proxy({ cause: 1 }, {
    has(o, k) { log.push('has ' + k); return k in o; },
    get(o, k) { log.push('get ' + k); return o[k]; },
  }));
  return log.join();
});
t('orden', () => {
  const log = [];
  new Error({ toString() { log.push('mensaje'); return ''; } }, { get cause() { log.push('causa'); } });
  return log.join();
});
const agg = new AggregateError([1, 'dos', new Error('tres')], 'varios', { cause: 'c' });
console.log(
  agg.errors.length,
  agg.message,
  agg.cause,
  AggregateError.length,
  agg instanceof Error,
  Object.getPrototypeOf(AggregateError) === Error,
  JSON.stringify(Object.getOwnPropertyDescriptor(agg, 'errors')).slice(0, 60),
  String(agg),
);
t('AggregateError sin lista', () => new AggregateError());
t('AggregateError de un iterable', () => new AggregateError(new Set([1, 2])).errors.join());
t('AggregateError copia la lista', () => {
  const list = [1];
  const e = new AggregateError(list);
  list.push(2);
  return e.errors.length;
});
for (const [name, message] of [
  ['N', 'm'], ['', 'm'], ['N', ''], ['', ''], [undefined, 'm'], ['N', undefined], [null, null], [1, 2],
]) t(`toString ${name} ${message}`, () => JSON.stringify(Error.prototype.toString.call({ name, message })));
t('toString de una primitiva', () => Error.prototype.toString.call('x'));
t('toString de una función', () => Error.prototype.toString.call(function f() { }));
class Mine extends TypeError {
  constructor(code) { super('código ' + code); this.code = code; }
  get name() { return 'Mine'; }
}
const mine = new Mine(7);
console.log(
  String(mine),
  mine instanceof Mine,
  mine instanceof TypeError,
  mine.code,
  Object.keys(mine),
  Object.prototype.toString.call(mine),
  mine.stack.split('\n')[0],
);
t(
  'prototype falso',
  () => Object.getPrototypeOf(
    Reflect.construct(Error, ['x'], Object.assign(function () { }, { prototype: 1 })),
  ) === Error.prototype,
);
t('isError', () => [
  Error.isError(new Mine(1)),
  Error.isError({ __proto__: Error.prototype }),
  Error.isError(1),
  Error.isError(new Proxy(new Error(), {})),
  Error.isError(),
].join());
t('sobrescribir', () => {
  const e = new Error('a');
  e.message = 'b';
  e.name = 'C';
  return [String(e), Object.keys(e).join()].join();
});
t('congelado', () => { const e = Object.freeze(new Error('a')); 'use strict'; e.message = 'b'; return e.message; });
