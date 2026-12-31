// Lo que un Proxy no puede decir aunque quiera: las comprobaciones de la norma sobre cada trampa.
const attempt = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', e.name + ':', e.message); }
};
const fixed = Object.defineProperties({ free: 1 }, {
  constant: { value: 1 },
  setterless: { get: undefined, set(v) {} },
  getterless: { get: () => 1, set: undefined },
  writable: { value: 1, writable: true },
});
const closed = Object.preventExtensions({ a: 1 });
const lie = (target, trap, result) => new Proxy(target, {
  [trap]: typeof result === 'function' ? result : () => result,
});

attempt('get de una constante', () => lie(fixed, 'get', 2).constant);
attempt('get de una constante, igual', () => lie(fixed, 'get', 1).constant);
attempt('get sin getter', () => lie(fixed, 'get', 2).setterless);
attempt('get sin getter, undefined', () => lie(fixed, 'get', undefined).setterless);
attempt('get de una escribible', () => lie(fixed, 'get', 2).writable);
attempt('set de una constante', () => Reflect.set(lie(fixed, 'set', true), 'constant', 5));
attempt('set sin setter', () => Reflect.set(lie(fixed, 'set', true), 'getterless', 5));
attempt('set que dice que no', () => { 'use strict'; lie(fixed, 'set', false).free = 1; });
attempt('has que esconde una fija', () => 'constant' in lie(fixed, 'has', false));
attempt('has que esconde en uno cerrado', () => 'a' in lie(closed, 'has', false));
attempt('has que esconde una libre', () => 'free' in lie(fixed, 'has', 0));
attempt('delete de una fija', () => Reflect.deleteProperty(lie(fixed, 'deleteProperty', true), 'constant'));
attempt('delete en uno cerrado', () => Reflect.deleteProperty(lie(closed, 'deleteProperty', true), 'a'));
attempt('delete que dice que no', () => { 'use strict'; delete lie({ a: 1 }, 'deleteProperty', false).a; });

const describe = (target, key, result) => Object.getOwnPropertyDescriptor(
  lie(target, 'getOwnPropertyDescriptor', result),
  key,
);
attempt('descriptor que esconde una fija', () => describe(fixed, 'constant', undefined));
attempt('descriptor que esconde en uno cerrado', () => describe(closed, 'a', undefined));
attempt('descriptor que esconde una libre', () => describe(fixed, 'free', undefined));
attempt('descriptor que no es un objeto', () => describe(fixed, 'free', 5));
attempt('descriptor null', () => describe(fixed, 'free', null));
attempt('descriptor inventado y fijo', () => describe({}, 'x', { value: 1, configurable: false }));
attempt('descriptor inventado y libre', () => describe({}, 'x', { value: 1, configurable: true }));
attempt('descriptor inventado en uno cerrado', () => describe(closed, 'x', { value: 1, configurable: true }));
attempt('descriptor distinto', () => describe(fixed, 'constant', { value: 2 }));
attempt('descriptor que dice no escribible', () => describe(fixed, 'writable', { value: 1, writable: false }));
attempt('descriptor completado', () => describe({}, 'x', { get: undefined, configurable: true }));

const define = (target, result, key, desc) => Reflect.defineProperty(lie(target, 'defineProperty', result), key, desc);
attempt('definir en uno cerrado', () => define(closed, true, 'x', { value: 1 }));
attempt('definir fija una que no existe', () => define({}, true, 'x', { value: 1, configurable: false }));
attempt('definir libre una que no existe', () => define({}, true, 'x', { value: 1, configurable: true }));
attempt('definir otra cosa sobre una fija', () => define(fixed, true, 'constant', { value: 2 }));
attempt('definir no escribible', () => define(fixed, true, 'writable', { configurable: false, writable: false }));
attempt('definir que dice que no', () => Object.defineProperty(lie({}, 'defineProperty', false), 'x', { value: 1 }));

for (const [name, target, result] of [
  ['sin una fija', fixed, []], [
    'con repetidas', {}, ['a', 'a'],
  ], ['con números', {}, [1]], ['que no es un objeto', {}, 5],
  [
    'parecido a un array', {}, { length: 1, 0: 'x' },
  ], ['inventa en uno cerrado', closed, ['a', 'b']], ['falta en uno cerrado', closed, []],
  ['justo en uno cerrado', closed, ['a']], ['con símbolos', {}, [Symbol.iterator, 'z']], ['con null', {}, [null]],
]) attempt('ownKeys ' + name, () => Reflect.ownKeys(lie(target, 'ownKeys', result)));

attempt('getPrototypeOf falso en uno cerrado', () => Object.getPrototypeOf(lie(closed, 'getPrototypeOf', null)));
attempt('getPrototypeOf falso en uno abierto', () => Object.getPrototypeOf(lie({}, 'getPrototypeOf', null)));
attempt('getPrototypeOf que no es un objeto', () => Object.getPrototypeOf(lie({}, 'getPrototypeOf', 5)));
attempt('setPrototypeOf en uno cerrado', () => Reflect.setPrototypeOf(lie(closed, 'setPrototypeOf', true), {}));
attempt('setPrototypeOf que dice que no', () => Object.setPrototypeOf(lie({}, 'setPrototypeOf', false), {}));
attempt('isExtensible que miente', () => Object.isExtensible(lie({}, 'isExtensible', false)));
attempt('preventExtensions que miente', () => Object.preventExtensions(lie({}, 'preventExtensions', true)));
attempt('preventExtensions que dice que no', () => Reflect.preventExtensions(lie({}, 'preventExtensions', false)));
attempt('construct que no da un objeto', () => new (lie(function () {}, 'construct', 5))());
attempt('trampa que no es una función', () => new Proxy({}, { get: 5 }).x);
attempt('trampa null', () => new Proxy({ x: 1 }, { get: null, has: undefined }).x);

const { proxy, revoke } = Proxy.revocable({ x: 1 }, {});
revoke();
revoke();
for (const [name, f] of Object.entries({
  get: () => proxy.x, set: () => { proxy.x = 1; }, has: () => 'x' in proxy, delete: () => delete proxy.x, keys: () => Object.keys(proxy),
  proto: () => Object.getPrototypeOf(proxy), instanceof: () => proxy instanceof Object, array: () => Array.isArray(proxy), typeof: () => typeof proxy,
  descriptor: () => Object.getOwnPropertyDescriptor(proxy, 'x'), extensible: () => Object.isExtensible(proxy), text: () => String(proxy), spread: () => ({ ...proxy }),
  json: () => JSON.stringify(proxy), again: () => typeof new Proxy(proxy, {}), forIn: () => {
    for (const k in proxy);
  }, equals: () => proxy == proxy,
})) attempt('revocado ' + name, f);
