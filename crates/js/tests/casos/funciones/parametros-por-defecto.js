// Los valores por defecto tienen su propio ámbito, entre los parámetros y el cuerpo.
const attempt = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', e.name + ':', e.message); }
};
var x = 'fuera';
attempt('ve a los anteriores', () => ((a, b = a + 1, c = a + b) => [a, b, c])(1));
attempt('no a los siguientes', () => ((a = b, b = 1) => [a, b])());
attempt('ni a sí mismo', () => ((a = a) => a)());
attempt('no ve los var del cuerpo', () => (function (a = () => x) { var x = 'dentro'; return [a(), x]; })());
attempt('un var con el mismo nombre empieza con su valor', () => (function (a, b = () => a) {
  var a;
  const before = a;
  a = 2;
  return [before, a, b()];
})(1));
attempt('y con una función', () => (function (a, b = () => a) { function a() {} return [typeof a, typeof b()]; })(1));
attempt('cambiar el parámetro desde dentro', () => (function (a, set = v => { a = v; }, get = () => a) {
  set(5);
  const after = a;
  a = 9;
  return [after, get()];
})(1));
attempt('undefined usa el valor', () => ((a = 1, b = 2, c = 3) => [a, b, c])(undefined, null, 0));
attempt('se evalúa cada vez', () => { let n = 0; const f = (a = ++n) => a; return [f(), f(), f(9), f()]; });
attempt(
  'this y arguments',
  () => (function (a = this.v, b = arguments.length, c = arguments[0]) { return [a, b, c]; }).call({ v: 7 }, undefined),
);
attempt('arguments no se enlaza', () => (function (a, b = 0) { a = 'cambiado'; return arguments[0]; })('original'));
attempt('arguments como parámetro', () => (function (arguments, b = arguments) { return [arguments, b]; })(1));
attempt('una variable llamada arguments', () => (function (a = arguments) {
  var arguments;
  return typeof arguments + a.length;
})(undefined, 2));
attempt('new.target', () => {
  function F(a = new.target) { this.t = a === F; }
  return [new F().t, (function (a = new.target) { return a; })()];
});
attempt('una función propia', () => (function f(a = f) { return a === f; })());
attempt('eval en un valor por defecto', () => (function (a = eval('var z = 1; z'), b = typeof z) {
  return [a, b, typeof z];
})());
attempt('eval en el cuerpo', () => (function (a = 1) { eval('var a = 2'); return a; })());
attempt('eval que declara y una función que lo busca', () => (function (a = eval('var q = 5'), f = () => q) {
  var q = 6;
  return [f(), q];
})());
attempt('desestructurar', () => (({ a = 1, b: { c = a } = {} } = {}, [d = c] = []) => [a, c, d])());
attempt('desestructurar con cierre', () => (function ({ a, get = () => a }) { a++; return [a, get()]; })({ a: 1 }));
attempt('resto', () => ((a, ...[b, ...c]) => [a, b, c])(1, 2, 3, 4));
attempt('resto con length', () => ((...{ length }) => length)(1, 2, 3));
attempt('longitudes', () => [
  (a, b = 1, c) => {}, (...a) => {}, (a, b) => {}, ({ a }, [b]) => {}, (a = 1) => {},
].map(f => f.length));
attempt('generadora', () => { function* g(a = (() => { throw new Error('al llamar'); })()) {} g(); });
attempt('asíncrona', () => {
  async function g(a = (() => { throw new Error('al llamar'); })()) {}
  const p = g();
  p.catch(e => console.log('después:', e.message));
  return typeof p.then;
});
attempt(
  'clase en un valor por defecto',
  () => ((A = class { static v = 1; }, B = class extends A {}) => [A.name, B.name, B.v])(),
);
attempt('método', () => ({ m(a = super.toString === Object.prototype.toString) { return a; } }).m());
attempt('setter', () => { let seen; const o = { set v(a = 5) { seen = a; } }; o.v = undefined; return seen; });
attempt('nombre deducido', () => ((f = () => {}, g = function () {}, h = class {}) => [f.name, g.name, h.name])());
attempt('orden con errores', () => {
  const log = [];
  const t = v => { log.push(v); return v; };
  ((a = t(1), { b = t(2) }, c = t(3)) => {})(undefined, {});
  return log;
});
attempt('muchos argumentos', () => ((a, b = 2) => [a, b])(...Array(1000).keys()));
attempt('en un constructor derivado', () => {
  class A { constructor(v) { this.v = v; } }
  class B extends A { constructor(a = 3, b = () => this) { super(a); this.same = b() === this; } }
  return new B();
});
attempt('this antes de super', () => {
  class A {}
  class B extends A { constructor(a = this) { super(); } }
  return new B();
});
