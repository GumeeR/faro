class Animal {
  constructor(name) { this.name = name; }
  speak() { return `${this.name} hace ruido`; }
  get kind() { return 'animal'; }
  static create(...a) { return new this(...a); }
  static who = 'Animal';
}
class Dog extends Animal {
  constructor(name, breed) { super(name); this.breed = breed; }
  speak() { return super.speak() + ' y ladra'; }
  get kind() { return super.kind + ' perro'; }
  static create(name) { return super.create(name, 'mestizo'); }
}
const d = Dog.create('Toby');
console.log(
  d,
  d.speak(),
  d.kind,
  Dog.who,
  Object.getPrototypeOf(Dog) === Animal,
  d instanceof Animal,
  Animal.create('Mia'),
);
class Puppy extends Dog { } console.log(new Puppy('Kid', 'x').speak(), Puppy.length, Dog.length, Puppy.name);
class Default extends Animal { constructor() { super(...arguments); } } console.log(new Default('z'));
class Order { constructor() { this.init(); } init() { this.a = 'base'; } }
class Sub extends Order { field = 'campo'; init() { this.a = this.field; } }
console.log(new Sub());
const log = [];
class L1 { constructor() { log.push('L1'); } }
class L2 extends L1 { constructor() { log.push('antes'); super(); log.push('después'); } }
new L2();
console.log(log.join());
for (const [name, f] of Object.entries({
  'sin super': () => new (class extends Animal { constructor() { } })(),
  'this antes': () => new (class extends Animal { constructor() { this.x = 1; super(); } })(),
  'super dos veces': () => new (class extends Animal { constructor() { super(); super(); } })(),
  'devuelve primitivo': () => new (class extends Animal { constructor() { super(); return 1; } })(),
  'devuelve undefined': () => new (class extends Animal { constructor() { super('u'); return undefined; } })(),
  'devuelve objeto': () => new (class extends Animal { constructor() { return { sin: 'super' }; } })(),
  'devuelve primitivo sin super': () => new (class extends Animal { constructor() { return 1; } })(),
  'extends null': () => new (class extends null { })(),
  'extends null con objeto': () => new (class extends null {
    constructor() { return Object.create(new.target.prototype); }
  })() instanceof Object,
  'extends número': () => class extends 5 { },
  'extends undefined': () => class extends undefined { },
  'extends flecha': () => class extends (() => { }) { },
  'extends generadora': () => class extends (function* () { }) { },
  'prototype malo': () => { function P() { } P.prototype = 5; return class extends P { }; },
  'prototype null': () => {
    function P() { }
    P.prototype = null;
    return Object.getPrototypeOf((class extends P { }).prototype);
  },
  'extends función': () => { function P() { this.p = 1; } return new (class extends P { q = 2; })(); },
  'extends proxy': () => new (class extends new Proxy(Animal, {}) { })('px').name,
  'extends bind': () => { class X extends Animal.bind(null) { } return 0; },
})) { try { console.log(name, f()); } catch (e) { console.log(name, e.name, e.message); } }
const mixin = Base => class extends Base { mixed() { return 'mezclado ' + this.name; } };
class M extends mixin(Animal) { }
console.log(new M('m').mixed(), new M('m') instanceof Animal, M.name, Object.getPrototypeOf(M).name);
let sideEffects = [];
class E extends (sideEffects.push('super'), Animal) {
  [(sideEffects.push('clave 1'), 'a')] = sideEffects.push('campo');
  static [(sideEffects.push('clave 2'), 'b')] = sideEffects.push('estático');
}
new E();
console.log(sideEffects.join());
Object.setPrototypeOf(Dog, class {
  constructor() { this.changed = true; }
  static create(...a) { return new this(...a); }
});
console.log(new Dog('n', 'b'));
