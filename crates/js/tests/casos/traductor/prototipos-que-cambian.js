// Lo que se ha usado mil veces por medio de un prototipo deja de ser cierto: cada sitio tiene que darse cuenta, y solo él.
const use = (f, n = 1000) => { let last; for (let i = 0; i < n; i++) last = f(); return last; };
const show = (name, ...values) => console.log(name + ':', values.map(String).join(' '));
const chain = () => {
  class A { f() { return 'A.f'; } static s() { return 'A.s'; } }
  class B extends A { }
  class C extends B { }
  class D extends C { }
  return { A, B, C, D, d: new D() };
};

for (const level of ['A', 'B', 'C', 'D']) {
  const all = chain(), d = all.d, proto = all[level].prototype;
  const read = () => d.f?.(), lacks = () => d.nothing, out = [use(read), use(lacks)];
  proto.f = () => level + ' nuevo';
  out.push(use(read));
  proto.f = () => level + ' cambiado';
  out.push(use(read));
  delete proto.f;
  out.push(use(read));
  proto.f = () => level + ' otra vez';
  proto.nothing = level;
  out.push(use(read), use(lacks));
  delete proto.nothing;
  out.push(use(lacks));
  show(level, ...out);
}

{
  const { A, B, C, D, d } = chain(), read = () => d.f?.(), out = [use(read)];
  Object.setPrototypeOf(C.prototype, { f: () => 'de otro' });
  out.push(use(read), d instanceof B);
  C.prototype.__proto__ = B.prototype;
  out.push(use(read), d instanceof B);
  Object.setPrototypeOf(B.prototype, null);
  out.push(use(read));
  B.prototype.f = () => 'B.f';
  out.push(use(read));
  Object.setPrototypeOf(d, A.prototype);
  out.push(use(read));
  d.__proto__ = { __proto__: { f: () => 'literal' } };
  out.push(use(read));
  Object.setPrototypeOf(d, D.prototype);
  out.push(use(read));
  show('de quién hereda', ...out);
  const call = () => D.s?.(), statics = [use(call)];
  Object.setPrototypeOf(C, class { static s() { return 'otra clase'; } });
  statics.push(use(call));
  C.s = () => 'C.s';
  statics.push(use(call));
  delete C.s;
  Object.setPrototypeOf(C, Function.prototype);
  statics.push(use(call));
  Object.setPrototypeOf(C, B);
  statics.push(use(call));
  show('lo de la clase', ...statics);
}

{
  const { A, B, d } = chain(), read = () => d.v, write = (v) => () => { d.v = v; return Object.hasOwn(d, 'v'); };
  B.prototype.v = 'valor';
  const out = [use(read)];
  B.prototype.v = 'otro valor';
  out.push(use(read));
  Object.defineProperty(B.prototype, 'v', { get() { return 'leído de ' + this.constructor.name; }, configurable: true });
  out.push(use(read));
  Object.defineProperty(B.prototype, 'v', { get() { return 'otra función'; }, configurable: true });
  out.push(use(read));
  let seen = 0;
  Object.defineProperty(B.prototype, 'v', { get: () => seen, set: () => { seen++; }, configurable: true });
  out.push(use(write(1)), use(read));
  Object.defineProperty(B.prototype, 'v', { value: 'fijo', writable: false, configurable: true });
  out.push(use(write(2)), use(read));
  Object.defineProperty(B.prototype, 'v', { value: 'corriente', writable: true, configurable: true });
  out.push(use(read), use(write('propio')), use(read));
  A.prototype.v = 'no se ve';
  out.push(use(read), delete d.v, use(read), delete B.prototype.v, use(read));
  show('de valor a función y al revés', ...out);
}

{
  // Cada vuelta añade a un objeto nuevo una propiedad que de pronto tiene algo que decir en su prototipo.
  class P { } const make = () => { const p = new P(); p.a = 1; p.b = 2; return p; }, keys = () => Object.keys(make()).join('');
  const out = [use(keys)];
  Object.defineProperty(P.prototype, 'b', { set(v) { this.c = v; }, configurable: true });
  out.push(use(keys));
  delete P.prototype.b;
  out.push(use(keys));
  Object.defineProperty(Object.prototype, 'a', { value: 0, writable: false, configurable: true });
  out.push(use(keys));
  delete Object.prototype.a;
  out.push(use(keys));
  show('añadir', ...out);
}

{
  // Unos nacen y otros mueren, con el recolector en medio.
  class Base { who() { return 'base'; } } let out = [];
  const old = new (class extends Base { })(), read = (o) => () => o.who();
  for (let turn = 0; turn < 12; turn++) {
    const young = Array.from({ length: 5 }, (_, i) => new (class extends Base { ['m' + i]() { } })());
    for (const o of young) use(read(o), 30);
    if (turn % 3 === 0) gc();
    Base.prototype.who = () => 'vez ' + turn;
    out.push(use(read(old), 30), ...new Set(young.map((o) => use(read(o), 30))));
  }
  show('herederos', ...out);
}

{
  const list = [1, 2, 3], sum = () => { let s = 0; for (const x of list) s += x; const [a, b] = list; return s * 100 + a * 10 + b; }, out = [use(sum)];
  const next = Object.getPrototypeOf([][Symbol.iterator]()), real = next.next, own = Array.prototype[Symbol.iterator];
  next.next = function () { const r = real.call(this); if (!r.done) r.value *= 2; return r; };
  out.push(use(sum));
  next.next = real;
  out.push(use(sum));
  Array.prototype[Symbol.iterator] = function* () { yield 7; yield 8; };
  out.push(use(sum));
  Array.prototype[Symbol.iterator] = own;
  out.push(use(sum));
  let closed = 0;
  next.return = () => { closed++; return {}; };
  out.push(use(sum), closed);
  delete next.return;
  closed = 0;
  out.push(use(sum), closed);
  show('recorrer', ...out);
}

{
  const bytes = new Uint8Array(5), size = () => bytes.length, out = [use(size)];
  const middle = Object.getPrototypeOf(Uint8Array.prototype), real = Object.getOwnPropertyDescriptor(middle, 'length');
  Object.defineProperty(Uint8Array.prototype, 'length', { value: 'tapada', configurable: true });
  out.push(use(size));
  delete Uint8Array.prototype.length;
  out.push(use(size));
  Object.defineProperty(middle, 'length', { get: () => 'otra', configurable: true });
  out.push(use(size));
  Object.defineProperty(middle, 'length', real);
  out.push(use(size));
  const text = () => 'abc'.shout?.();
  out.push(use(text));
  String.prototype.shout = function () { return this.toUpperCase(); };
  out.push(use(text));
  delete String.prototype.shout;
  Object.prototype.shout = () => 'de todos';
  out.push(use(text));
  delete Object.prototype.shout;
  out.push(use(text));
  show('lo predefinido', ...out);
}

{
  // Muchas más veces de las que se vuelve a traducir un sitio.
  const { A, B, d } = chain(), read = () => d.f(), out = [];
  for (let i = 0; i < 40; i++) {
    const proto = i % 2 ? A.prototype : B.prototype;
    proto['x' + i] = i;
    if (i % 5 === 0) A.prototype.f = () => 'vez ' + i;
    const got = use(read, 60);
    if (i % 5 === 0) out.push(got);
  }
  show('una y otra vez', ...out);
}

{
  // Un prototipo que cambia mientras se está usando.
  class Self { step(i) { if (i % 100 === 50) Self.prototype.step = i % 200 === 50 ? other : first; return 1; } }
  const first = Self.prototype.step, other = function (i) { if (i % 100 === 50) Self.prototype.step = first; return 1000; }, o = new Self();
  let sum = 0;
  for (let i = 0; i < 1000; i++) sum += o.step(i);
  show('sobre la marcha', sum);
}

{
  // Prototipos que no son de ninguna clase, con pocas y con muchas propiedades.
  for (const count of [0, 3, 20, 600]) {
    const proto = {}, o = Object.create(Object.create(proto));
    for (let i = 0; i < count; i++) proto['k' + i] = i;
    const read = () => o.last, out = [use(read, 200)];
    proto.last = 'está';
    out.push(use(read, 200));
    for (let i = 0; i < count; i += 2) delete proto['k' + i];
    out.push(use(read, 200), Object.keys(proto).length);
    Object.freeze(proto);
    try { (() => { 'use strict'; proto.last = 1; })(); } catch (e) { out.push(e.constructor.name); }
    o.last = 'propia';
    out.push(use(read, 200), Object.hasOwn(o, 'last'), Object.isFrozen(proto));
    show('con ' + count, ...out);
  }
}

{
  // Lo mismo que se escribía antes de que hubiera clases.
  function Animal(name) { this.name = name; }
  Animal.prototype.speak = function () { return this.name + ' calla'; };
  function Dog() { Animal.apply(this, arguments); }
  Dog.prototype = Object.create(Animal.prototype);
  Dog.prototype.constructor = Dog;
  Dog.prototype.sit = function () { return 'sentado'; };
  const dog = new Dog('Tim'), read = () => dog.speak() + ', ' + dog.sit(), out = [use(read)];
  Dog.prototype.speak = function () { return Animal.prototype.speak.call(this) + ' y ladra'; };
  out.push(use(read), Object.keys(Dog.prototype), dog instanceof Animal, dog.constructor.name);
  Dog.prototype = { sit: () => 'de pie', __proto__: Animal.prototype };
  out.push(use(read), new Dog('Luna').sit(), dog instanceof Dog);
  show('sin clases', ...out.map((x) => '[' + x + ']'));
}
