// Métodos, accesores y estáticos privados, y lo que pasa al usarlos con un objeto que no los tiene.
const t = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', `${e.name}: ${e.message}`); }
};
class A {
  #field = 1;
  #method() { return 'm' + this.#field; }
  get #both() { return this.#field; }
  set #both(v) { this.#field = v; }
  get #only() { return 'g'; }
  set #write(v) { this.log = v; }
  static #count = 0; static #make() { return ++A.#count; } static get #total() { return A.#count; }
  read(o = this) { return o.#field; }
  write(v, o = this) { o.#field = v; return o.#field; }
  call(o = this) { return o.#method(); }
  getBoth(o = this) { return o.#both; }
  setBoth(v, o = this) { return o.#both = v; }
  has(o) { return [#field in o, #method in o, #both in o].join(); }
  setMethod() { this.#method = 1; }
  setOnly() { this.#only = 1; }
  readWrite() { return this.#write; }
  setWrite() { return this.#write = 5; }
  incr() {
    return [
      this.#field++, ++this.#field, this.#field--, --this.#field, this.#both++, this.#both += 5, this.#field ??= 9,
      this.#field &&= 7, this.#field ||= 8, this.#field **= 2,
    ].join();
  }
  optional(o) { return [o?.#field, o?.#method?.(), o?.x?.#field].join('|'); }
  static make() { return A.#make(); }
  static total(o = this) { return o.#total; }
  destructure() { ({ a: this.#field, b: [this.#both] } = { a: 5, b: [6] }); return this.#field; }
  del() { return delete this.other; }
  name() { return this.#method.name + '|' + A.#make.name; }
  same(o) { return this.#method === o.#method; }
  bound() { const f = this.#method; return f.call(new A()); }
  tag() { return this.#tagged`a${1}b`; }
  #tagged(s, v) { return s.join() + v; }
  spread() { return [...this.#items()].join(); }
  *#items() { yield 1; yield 2; }
  async #later() { return this.#field; }
  wait() { return this.#later(); }
}
const a = new A(), other = {};
t('leer', () => a.read());
t('escribir', () => a.write(3));
t('llamar', () => a.call());
t('acceso', () => [a.getBoth(), a.setBoth(4), a.getBoth()].join());
t('incrementos', () => a.incr());
t('opcional', () => [a.optional(a), a.optional(null), a.optional(undefined)].join(' '));
t('desestructurar', () => a.destructure());
t('nombre', () => a.name());
t('el mismo método', () => a.same(new A()));
t('método suelto', () => a.bound());
t('plantilla', () => a.tag());
t('generador', () => a.spread());
a.wait().then(v => console.log('asíncrono', v));
t('leer ajeno', () => a.read(other));
t('escribir ajeno', () => a.write(1, other));
t('llamar ajeno', () => a.call(other));
t('acceso ajeno', () => a.getBoth(other));
t('escribir acceso ajeno', () => a.setBoth(1, other));
t('leer de null', () => a.read(null));
t('leer de número', () => a.read(5));
t('método asignado', () => a.setMethod());
t('solo lectura', () => a.setOnly());
t('solo escritura', () => a.readWrite());
t('escribir', () => a.setWrite());
t('in', () => [a.has(a), a.has(other), a.has(new Proxy(a, {}))].join(' '));
t('in de algo que no es objeto', () => a.has(1));
t('proxy', () => a.read(new Proxy(a, {})));
t('Object.create', () => a.read(Object.create(a)));
t('estático', () => [A.make(), A.make(), A.total()].join());
t('estático desde una subclase', () => { class B extends A { } return B.total(); });
t('subclase', () => {
  class B extends A { #field = 'b'; mine() { return this.#field + this.read(); } }
  return new B().mine();
});
t('no se ven', () => [Object.keys(a), Reflect.ownKeys(a), JSON.stringify(a)].join('|'));
console.log(a);
t('dos veces', () => {
  class R { constructor(o) { return o; } }
  class P extends R { #x = 1; }
  const o = {};
  new P(o);
  new P(o);
});
t('método dos veces', () => {
  class R { constructor(o) { return o; } }
  class P extends R { #x() { } }
  const o = {};
  new P(o);
  new P(o);
});
t('marcar a otro', () => {
  class R { constructor(o) { return o; } }
  class P extends R { #x = 7; static get(o) { return o.#x; } }
  const o = Object.freeze({});
  new P(o);
  return P.get(o);
});
t('antes de super', () => {
  class B extends A { constructor() { const f = () => this.read(); f(); super(); } }
  new B();
});
t('orden', () => {
  const log = [];
  class O {
    #a = log.push('a');
    [(log.push('clave'), 'b')] = log.push('b');
    #m() { }
    constructor() { log.push(typeof this.#m); }
  }
  new O();
  return log.join();
});
t('método en campo', () => { class O { x = this.#m(); #m() { return 'listo'; } } return new O().x; });
class Outer { #o = 'fuera'; Inner = class { #i = 'dentro'; both(outer) { return outer.#o + this.#i; } }; }
t('clases anidadas', () => { const o = new Outer(); return new o.Inner().both(o); });
class Shadow { #x = 1; m() { return class { #x = 2; get(o) { return o.#x; } }; } }
t('tapado', () => { const s = new Shadow(), C = s.m(); return new C().get(new C()); });
t('tapado con otra', () => { const s = new Shadow(), C = s.m(); return new C().get(s); });
