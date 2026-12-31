// `arguments`: enlazado a los parámetros en funciones sin complicaciones, independiente en las demás.
function sloppy(a, b) {
  arguments[0] = 'x';
  b = 'y';
  arguments[2] = 'z';
  return [a, b, arguments[0], arguments[1], arguments[2], arguments.length, sloppy.length];
}
console.log(sloppy(1), sloppy(1, 2), sloppy(1, 2, 3));
function strict(a) { 'use strict'; arguments[0] = 'x'; a = 'y'; return [a, arguments[0]]; }
console.log(strict(1));
console.log((function (a, b = 2) {
  arguments[0] = 'x';
  return [a, arguments.length];
})(1), (function (a, ...r) {
  a = 5;
  return [arguments[0], r];
})(1, 2), (function ({ a }) { return arguments.length; })({ a: 1 }));
function info() { return arguments; }
const x = info(1, 'dos', null);
console.log(
  x, x.length, typeof x, Array.isArray(x), [...x], Object.keys(x), Object.prototype.toString.call(x),
  Array.prototype.slice.call(x, 1),
);
console.log(
  Object.getOwnPropertyDescriptor(x, 'length'),
  Object.getOwnPropertyNames(x),
  typeof x.callee,
  x[Symbol.iterator] === Array.prototype.values,
);
try { (function () { 'use strict'; return arguments.callee; })(); } catch (e) { console.log(e.name, e.message); }
function del(a) {
  delete arguments[0];
  a = 2;
  const r = [arguments[0], 0 in arguments];
  arguments[0] = 3;
  return [...r, a];
}
console.log(del(1));
function def(a) {
  Object.defineProperty(arguments, '0', { value: 9 });
  const first = a;
  a = 10;
  return [first, arguments[0]];
}
console.log(def(1));
function frozen(a) { Object.defineProperty(arguments, '0', { writable: false }); a = 7; return arguments[0]; }
console.log(frozen(1));
function getter(a) { Object.defineProperty(arguments, '0', { get: () => 'g' }); a = 1; return [arguments[0], a]; }
console.log(getter(0));
function len() { arguments.length = 1; return [...arguments]; }
console.log(len(1, 2, 3));
console.log((function () { return (() => arguments[0])(); })('de fuera'), (function () {
  return ((...args) => args.length)(...arguments);
})(1, 2, 3));
console.log((function f(n) {
  return n ? arguments.callee(n - 1) + n : 0;
})(4), Math.max.apply(null, (function () { return arguments; })(3, 9, 4)));
function dup(a, a) { return [a, arguments[0], arguments[1]]; }
console.log(dup(1, 2));
function captured(a) { const f = () => a; arguments[0] = 'cambiado'; return f(); }
console.log(captured('orig'));
function assign() { arguments = 'otro'; return arguments; }
console.log(assign(1));
function shadow(arguments) { return arguments; }
console.log(shadow('p'), (function () { let arguments = 'let'; return arguments; })(), (function () {
  { function arguments() { } }
  return typeof arguments;
})());
console.log((function (a, b) {
  [a, b] = [b, a];
  return [...arguments];
})(1, 2), JSON.stringify((function () { return arguments; })('a', { b: 1 })));
