// Los nombres privados son de la clase, no del nombre: quién los tiene, desde cuándo y qué se puede hacer con ellos.
const attempt = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', e.name + ':', e.message); }
};
class A {
  #x = 1;
  #calls = 0;
  static #count = 0;
  static #registry = new WeakSet();
  #method() { this.#calls++; return `#method ${this.#x}`; }
  get #accessor() { return 'get ' + this.#x; }
  set #accessor(v) { this.#x = v * 2; }
  get #readonly() { return 'solo leer'; }
  set #writeonly(v) { this.#x = v; }
  static #helper(o) { return o.#x; }
  constructor() { A.#count++; A.#registry.add(this); }
  run(name, ...args) {
    return {
      x: () => this.#x, inc: () => [
        this.#x++, ++this.#x, this.#x **= 2, this.#x ??= 5,
      ], method: () => this.#method(), calls: () => (this.#method(), this.#calls),
      accessor: () => {
        this.#accessor = args[0];
        return this.#accessor;
      }, compound: () => { this.#accessor += 1; return this.#x; },
      writeMethod: () => { this.#method = 1; }, readWriteonly: () => this.#writeonly, writeReadonly: () => { this.#readonly = 1; },
      destructure: () => {
        ({ a: this.#x, b: [this.#calls] } = { a: 'desde patrón', b: [99] });
        return [this.#x, this.#calls];
      },
      loop: () => {
        for (this.#x of [7, 8]);
        return this.#x;
      }, optional: () => [this?.#x, args[0]?.#x, args[0]?.#method()], template: () => this.#method`x`,
      same: () => this.#method === new A().#method, name: () => this.#method.name, bound: () => {
        const { run } = this;
        return typeof run;
      },
      in: () => [
        #x in this, #x in {}, #method in this, #accessor in Object.create(this),
      ], inBad: () => #x in 5, spread: () => ({ ...this }), other: () => args[0].#x, helper: () => A.#helper(args[0]),
      statics: () => [
        A.#count > 0, A.#registry.has(this),
      ], arrow: () => (() => (() => this.#x)())(), json: () => JSON.stringify(this), keys: () => Reflect.ownKeys(this),
    }[name]();
  }
}
const a = new A();
for (const name of [
  'x', 'inc', 'method', 'calls', 'compound', 'writeMethod', 'readWriteonly', 'writeReadonly', 'destructure', 'loop',
  'template', 'same', 'name', 'bound', 'in', 'inBad', 'spread', 'statics', 'arrow', 'json', 'keys',
]) attempt(name, () => new A().run(name));
attempt('accessor', () => a.run('accessor', 21));
attempt('optional', () => a.run('optional', undefined));
for (const [name, other] of Object.entries({
  mismo: a, otro: new A(), heredero: Object.create(a), proxy: new Proxy(a, {}), nada: null, número: 5, función: A,
})) attempt('ajeno ' + name, () => a.run('other', other));
attempt('estática con otro', () => a.run('helper', {}));

// Cada evaluación de una clase crea nombres nuevos.
const make = () => class { #p = 'p'; static read(o) { return o.#p; } };
const One = make(), Two = make();
attempt('misma clase', () => One.read(new One()));
attempt('otra evaluación', () => One.read(new Two()));

// Un constructor que devuelve otro objeto pone los privados ahí.
class Give { constructor(o) { return o; } }
class Stamp extends Give { #mark = 'marcado'; static has(o) { return #mark in o; } static read(o) { return o.#mark; } }
const plain = {};
new Stamp(plain);
attempt('objeto marcado', () => [Stamp.has(plain), Stamp.read(plain), Object.keys(plain)]);
attempt('marcar dos veces', () => new Stamp(plain));
attempt('marcar uno congelado', () => {
  const frozen = Object.freeze({});
  new Stamp(frozen);
  return Stamp.read(frozen);
});
attempt('marcar una función', () => { const f = () => {}; new Stamp(f); return Stamp.has(f); });

// Antes de que exista el campo.
class Early { constructor() { this.look?.(); } }
class Late extends Early {
  #v = 'listo';
  look() { try { console.log('  pronto:', this.#v); } catch (e) { console.log('  pronto !', e.message); } }
}
new Late().look();
class Order { a = this.#b; #b = 1; }
attempt('campo que usa otro posterior', () => new Order());
class Methods { a = this.#m(); #m() { return 'los métodos ya están'; } }
attempt('pero los métodos sí', () => new Methods().a);

// Clases dentro de clases.
class Outer {
  #o = 'outer';
  static Inner = class { #i = 'inner'; read(o) { return [this.#i, o.#o]; } };
  shadow() { return class { #o = 'tapado'; static read(x) { return x.#o; } }; }
}
attempt('de dentro a fuera', () => new Outer.Inner().read(new Outer()));
attempt('tapado', () => new Outer().shadow().read(new Outer()));
for (const code of [
  'class C { #a; #a; }',
  'class C { get #a() {} set #a(v) {} }',
  'class C { get #a() {} get #a() {} }',
  'class C { static get #a() {} set #a(v) {} }',
  'class C { #constructor; }',
  'class C { m() { this.#zz; } }',
  'class C { m() { delete this.#a; } #a; }',
  'class C { #a; m() { return #a; } }',
  'class C { #a; m() { return #a in {} in {}; } }',
  'x.#y',
  'class C extends (o.#q) { #q; }',
  'class C { [this.#k] = 1; #k; }',
]) {
  try { (0, eval)(code); console.log('bien', code); } catch (e) { console.log(e.name + ':', e.message, '←', code); }
}
