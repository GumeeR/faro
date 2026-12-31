prueba('of como nombre', () => {
  const of = [1, 2], out = [];
  for (const x of of) out.push(x);
  for (var of2 of of) out.push(of2);
  log(out, lanza(() => { for (let of of of); })); // la lista se evalúa con el nuevo `of` en su zona muerta
});
prueba('get y set como propiedades y métodos', () => {
  const get = 'g', set = 's';
  const o = { get, set }, p = { get() { return 1; }, set(v) { return v; } }, q = { get: 5, set: 6 }, r = { get get() { return 'gg'; }, set set(v) { this.v = v; } };
  r.set = 9;
  log(o, p.get() + p.set(2), q, r.get, r.v);
});
prueba('nombres raros para un accesor', () => {
  const o = { get 'con espacio'() { return 1; }, get 10() { return 2; }, get [`cal${'culado'}`]() { return 3; }, get if() { return 4; }, get static() { return 5; } };
  log(o['con espacio'], o[10], o.calculado, o.if, o.static);
});
prueba('static dentro de una clase', () => {
  class A { static static() { return 'método estático static'; } static get = 'campo get'; get = 'instancia'; static set() { return 'set'; } static = 'campo static'; static async = 1; static async async2() {} }
  log(A.static(), A.get, new A().get, A.set(), new A().static, A.async, A.async2.constructor.name);
  class B { static() { return 'método'; } }
  log(new B().static());
});
prueba('static fuera de una clase', () => {
  log(eval('var static = 1; static'), lanza(() => eval('"use strict"; var static')));
});
