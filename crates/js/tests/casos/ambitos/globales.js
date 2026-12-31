// `var` y `function` crean propiedades del objeto global; `let`, `const` y `class`, no.
var v = 1;
let l = 2;
const c = 3;
class K { }
function f() { }
implicit = 4;
console.log(globalThis.v, globalThis.l, globalThis.c, globalThis.K, typeof globalThis.f, globalThis.implicit);
console.log(Object.getOwnPropertyDescriptor(globalThis, 'v'), Object.getOwnPropertyDescriptor(globalThis, 'implicit'));
globalThis.v = 10;
console.log(v);
globalThis.l = 'propiedad';
console.log(l, globalThis.l);
globalThis.added = 'sí';
console.log(added);
console.log(delete globalThis.v, delete globalThis.implicit, typeof implicit, v);
console.log(this === globalThis, (function () { return this; })() === globalThis, (() => this)() === globalThis);
try { missing; } catch (e) { console.log(e.name, e.message); }
console.log(typeof missing);
try { (function () { 'use strict'; undeclared = 1; })(); } catch (e) { console.log(e.name, e.message); }
undefined = 5; NaN = 5; Infinity = 5;
console.log(undefined, NaN, Infinity);
try { (function () { 'use strict'; undefined = 1; })(); } catch (e) { console.log(e.name, e.message); }
Object.defineProperty(globalThis, 'accessor', {
  get() { return 'leído'; },
  set(x) { console.log('puesto', x); },
  configurable: true,
});
console.log(accessor);
accessor = 7;
accessor += '!';
(0, eval)('var fromEval = 1; let letEval = 2;');
console.log(fromEval, typeof letEval, delete globalThis.fromEval, typeof fromEval);
(0, eval)('function fnEval() { return "f"; }');
console.log(fnEval());
Object.defineProperty(globalThis, 'ro', { value: 1 });
ro = 2;
console.log(ro);
try { (0, eval)('let v2 = 1; var v2 = 2;'); } catch (e) { console.log(e.name, e.message); }
try { (0, eval)('var l;'); } catch (e) { console.log(e.name, e.message); }
console.log(
  globalThis.globalThis === globalThis,
  Object.prototype.hasOwnProperty.call(globalThis, 'globalThis'),
  'Array' in globalThis,
  Object.keys(globalThis).includes('Array'),
);
var Array2 = Array;
var { d1, d2: [d3] } = { d1: 1, d2: [2] };
console.log(globalThis.d1, globalThis.d3);
