// `Reflect.set` con un receptor distinto: quién acaba con la propiedad.
const t = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', `${e.name}: ${e.message}`); }
};
const show = o => JSON.stringify(o);
t('sin receptor', () => { const o = {}; return [Reflect.set(o, 'a', 1), show(o)].join(); });
t('receptor sin la propiedad', () => {
  const o = { a: 0 }, r = {};
  return [Reflect.set(o, 'a', 1, r), show(o), show(r)].join(' ');
});
t('receptor con ella', () => {
  const o = {}, r = { a: 5 };
  return [Reflect.set(o, 'a', 1, r), show(o), show(r)].join(' ');
});
t('receptor que no es objeto', () => Reflect.set({}, 'a', 1, 5));
t('receptor de solo lectura', () => Reflect.set({}, 'a', 1, Object.freeze({ a: 0 })));
t('receptor cerrado', () => Reflect.set({}, 'a', 1, Object.preventExtensions({})));
t('receptor con acceso', () => Reflect.set({}, 'a', 1, { set a(v) { console.log('no se llama'); } }));
t('destino con acceso', () => {
  const r = {};
  const o = { set a(v) { this.b = v; } };
  return [Reflect.set(o, 'a', 1, r), show(r), show(o)].join(' ');
});
t('destino con acceso sin set', () => Reflect.set({ get a() { return 1; } }, 'a', 2));
t('destino de solo lectura', () => {
  const r = {};
  return [Reflect.set(Object.freeze({ a: 0 }), 'a', 1, r), show(r)].join(' ');
});
t('heredada de solo lectura', () => {
  const o = Object.create(Object.freeze({ a: 0 }));
  return [Reflect.set(o, 'a', 1), show(o)].join(' ');
});
t('atributos del receptor', () => {
  const r = Object.defineProperty({}, 'a', { value: 0, writable: true });
  Reflect.set({}, 'a', 1, r);
  return show(Object.getOwnPropertyDescriptor(r, 'a'));
});
t('atributos de una nueva', () => {
  const r = {};
  Reflect.set(Object.defineProperty({}, 'a', { value: 0, writable: true }), 'a', 1, r);
  return show(Object.getOwnPropertyDescriptor(r, 'a'));
});
t('array como receptor', () => {
  const r = [];
  return [Reflect.set({}, 'length', 3, r), r.length, Reflect.set({}, 1, 'x', r), show(r)].join(' ');
});
t('longitud imposible', () => Reflect.set([], 'length', -1));
t('índice en un array de longitud fija', () => {
  const a = Object.defineProperty([1], 'length', { writable: false });
  return [Reflect.set(a, 1, 2), Reflect.set(a, 0, 9), show(a)].join(' ');
});
t('proxy como receptor', () => {
  const log = [];
  const r = new Proxy({}, {
    getOwnPropertyDescriptor(t, k) { log.push('gopd ' + k); },
    defineProperty(t, k, d) { log.push('define ' + k + show(d)); return Reflect.defineProperty(t, k, d); },
  });
  return [Reflect.set({}, 'a', 1, r), log.join('; ')].join(' ');
});
t('super.x = v escribe en this', () => {
  class A { }
  class B extends A { put() { super.x = 5; return Object.hasOwn(this, 'x') && !Object.hasOwn(A.prototype, 'x'); } }
  return new B().put();
});
t('texto como destino', () => Reflect.set(new String('ab'), 0, 'x'));
t('símbolo', () => { const s = Symbol(), o = {}; Reflect.set(o, s, 1); return o[s]; });
