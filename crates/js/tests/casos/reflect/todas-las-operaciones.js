// Reflect con argumentos normales, con receptores ajenos y con lo que no es un objeto.
const attempt = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', e.name + ':', e.message); }
};
for (const name of Reflect.ownKeys(Reflect)) {
  if (typeof Reflect[name] !== 'function') { console.log(name, Reflect[name]); continue; }
  attempt(`${name} (${Reflect[name].length}) sin nada`, () => Reflect[name]());
  attempt(`${name} con un número`, () => Reflect[name](5, 'x', {}));
}
const parent = { get who() { return this.name; }, set who(value) { this.name = value; }, plain: 1 };
const child = Object.create(parent, { name: { value: 'hijo', writable: true, enumerable: true, configurable: true } });
attempt('get con receptor', () => [
  Reflect.get(child, 'who'),
  Reflect.get(child, 'who', { name: 'otro' }),
  Reflect.get(parent, 'plain', 5),
  Reflect.get([1, 2], 1),
  Reflect.get(child, 'nada'),
]);
attempt('get con receptor primitivo', () => {
  'use strict';
  return Reflect.get({ get x() { 'use strict'; return typeof this; } }, 'x', 5);
});
attempt('set con receptor', () => {
  const other = {};
  return [
    Reflect.set(child, 'who', 'nuevo', other),
    other,
    child.name,
    Reflect.set(child, 'plain', 2, other),
    other,
    parent.plain,
  ];
});
attempt('set con receptor primitivo', () => Reflect.set({}, 'x', 1, 5));
attempt('set con receptor cerrado', () => [
  Reflect.set({}, 'x', 1, Object.preventExtensions({})),
  Reflect.set({}, 'x', 1, Object.freeze({ x: 0 })),
]);
attempt('set con receptor de solo lectura', () => {
  const target = Object.defineProperty({}, 'x', { value: 1 });
  return [Reflect.set(target, 'x', 2), Reflect.set({}, 'x', 2, target), Reflect.set(target, 'x', 1)];
});
attempt('set con receptor que tiene un accessor', () => {
  let seen = 'no';
  const receiver = { set x(v) { seen = v; } };
  return [Reflect.set({}, 'x', 1, receiver), seen];
});
attempt('set sin getter ni setter', () => Reflect.set({ get x() { return 1; } }, 'x', 1));
attempt('has', () => [
  Reflect.has(child, 'plain'), Reflect.has(child, 'nada'), Reflect.has([1], 0), Reflect.has([1], 'length'),
]);
attempt('ownKeys', () => Reflect.ownKeys({
  b: 1, 2: 1, a: 1, 1: 1, [Symbol('s')]: 1, '-1': 1, '01': 1, 4294967295: 1, 4294967294: 1,
}));
attempt('ownKeys de una función', () => Reflect.ownKeys(function f(a, b) {}).sort());
attempt('ownKeys de una clase', () => Reflect.ownKeys(class { static z = 1; static a() {} static #p; }));
attempt('ownKeys de un array', () => Reflect.ownKeys([, 'x']));
attempt('ownKeys de un texto', () => Reflect.ownKeys(Object.assign(new String('ab'), { x: 1, 5: 1 })));
attempt('defineProperty', () => {
  const o = {};
  return [
    Reflect.defineProperty(o, 'x', { value: 1 }),
    Reflect.defineProperty(o, 'x', { value: 2 }),
    Reflect.defineProperty(o, 'x', { value: 1 }),
    Object.getOwnPropertyDescriptor(o, 'x'),
  ];
});
attempt('defineProperty mezclado', () => Reflect.defineProperty({}, 'x', { value: 1, get() {} }));
attempt('defineProperty sin descriptor', () => Reflect.defineProperty({}, 'x'));
attempt('defineProperty en un array', () => {
  const a = [1, 2, 3];
  return [
    Reflect.defineProperty(a, 'length', { value: 1 }),
    a,
    Reflect.defineProperty(a, 'length', { value: 5, writable: false }),
    Reflect.defineProperty(a, 7, { value: 1 }),
    a.length,
  ];
});
attempt('defineProperty length mala', () => Reflect.defineProperty([], 'length', { value: -1 }));
attempt('deleteProperty', () => {
  const o = { a: 1 };
  return [
    Reflect.deleteProperty(o, 'a'),
    Reflect.deleteProperty(o, 'a'),
    Reflect.deleteProperty(Object.freeze([1]), 0),
    Reflect.deleteProperty([], 'length'),
  ];
});
attempt('getOwnPropertyDescriptor', () => [
  Reflect.getOwnPropertyDescriptor({ get x() { return 1; } }, 'x'),
  Reflect.getOwnPropertyDescriptor([1], 'length'),
  Reflect.getOwnPropertyDescriptor({}, 'x'),
]);
attempt('prototipos', () => {
  const o = {};
  return [
    Reflect.getPrototypeOf([]) === Array.prototype,
    Reflect.setPrototypeOf(o, null),
    Reflect.getPrototypeOf(o),
    Reflect.setPrototypeOf(Object.freeze({}), {}),
    Reflect.setPrototypeOf(Object.freeze({}), Object.prototype),
    Reflect.setPrototypeOf(Object.prototype, {}),
  ];
});
attempt('ciclo de prototipos', () => {
  const a = {}, b = Object.create(a);
  return [Reflect.setPrototypeOf(a, b), Reflect.setPrototypeOf(a, a)];
});
attempt('setPrototypeOf malo', () => Reflect.setPrototypeOf({}, 5));
attempt('extensible', () => {
  const o = {};
  return [Reflect.isExtensible(o), Reflect.preventExtensions(o), Reflect.isExtensible(o), Reflect.preventExtensions(o)];
});
attempt('apply', () => [
  Reflect.apply(Math.max, null, [1, 3, 2]),
  Reflect.apply(function (...args) { return [this === undefined, args]; }, 1, { length: 2, 1: 'x' }),
  Reflect.apply(String.prototype.slice, 'hola', [1]),
]);
class Base { constructor(...args) { this.args = args; this.target = new.target.name; } }
class Other {}
attempt('construct', () => [
  Reflect.construct(Base, [1, 2]),
  Reflect.construct(Base, [], Other),
  Reflect.construct(Base, [], Other) instanceof Other,
  Reflect.construct(Array, [3], Other).length,
]);
attempt('construct con prototype que no es un objeto', () => {
  function Odd() {}
  Odd.prototype = 5;
  return Object.getPrototypeOf(Reflect.construct(Base, [], Odd)) === Object.prototype;
});
attempt('construct con una flecha', () => Reflect.construct(() => {}, []));
attempt('construct con new.target malo', () => Reflect.construct(Base, [], () => {}));
