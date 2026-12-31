// `globalThis` y las variables que crea un guion.
var declared = 1;
let lexical = 2;
const constant = 3;
function declaredFunction() { }
class DeclaredClass { }
implicit = 4;
console.log(
  typeof globalThis,
  globalThis === this,
  globalThis.globalThis === globalThis,
  globalThis.declared,
  globalThis.lexical,
  globalThis.constant,
  typeof globalThis.declaredFunction,
  globalThis.DeclaredClass,
  globalThis.implicit,
);
console.log(
  Object.getOwnPropertyDescriptor(globalThis, 'declared'),
  Object.getOwnPropertyDescriptor(globalThis, 'implicit'),
  Object.getOwnPropertyDescriptor(globalThis, 'declaredFunction').configurable,
  Object.getOwnPropertyDescriptor(globalThis, 'undefined'),
  Object.getOwnPropertyDescriptor(globalThis, 'globalThis').enumerable,
);
console.log(
  delete globalThis.declared, delete globalThis.implicit, typeof declared, typeof implicit,
  delete globalThis.undefined, 'lexical' in globalThis,
);
globalThis.dynamic = 5;
console.log(dynamic);
dynamic++;
console.log(globalThis.dynamic);
Object.defineProperty(globalThis, 'accessor', {
  get() { return 'leído'; },
  set(v) { console.log('escrito', v); },
  configurable: true,
});
console.log(accessor);
accessor = 1;
delete globalThis.accessor;
console.log(typeof accessor);
undefined = 1;
NaN = 2;
Infinity = 3;
console.log(undefined, NaN, Infinity);
try { (function () { 'use strict'; undefined = 1; })(); } catch (e) { console.log(e.name, e.message); }
try { (function () { 'use strict'; noExiste = 1; })(); } catch (e) { console.log(e.name, e.message); }
globalThis.lexical = 'propiedad';
console.log(lexical, globalThis.lexical);
delete globalThis.lexical;
var later;
console.log(later, 'later' in globalThis);
try { console.log(tdz); } catch (e) { console.log(e.name, e.message); }
let tdz = 1;
try { (0, eval)('let lexical = 5'); } catch (e) { console.log(e.name, e.message); }
try { (0, eval)('var lexical = 5'); } catch (e) { console.log(e.name, e.message); }
try { (0, eval)('let declared = 5; declared'); console.log(declared); } catch (e) { console.log(e.name, e.message); }
(0, eval)('var fromEval = 7');
console.log(Object.getOwnPropertyDescriptor(globalThis, 'fromEval'), delete globalThis.fromEval);
Object.prototype.inherited = 'del prototipo';
console.log(inherited, typeof inherited);
inherited = 'propia';
console.log(Object.hasOwn(globalThis, 'inherited'), Object.prototype.inherited);
delete globalThis.inherited;
delete Object.prototype.inherited;
function shadow() { return typeof declaredFunction; }
console.log(shadow());
var declaredFunction = 'ahora texto';
console.log(shadow());
{ function inBlock() { return 'bloque'; } }
console.log(inBlock(), typeof globalThis.inBlock);
if (true) { function conditional() { } }
console.log(typeof conditional);
try { undefinedFunction(); } catch (e) { console.log(e.message); }
console.log(typeof undefinedFunction);
this.viaThis = 1;
console.log(viaThis);
(function () { this.viaSloppy = 2; })();
console.log(viaSloppy);
console.log((() => this === globalThis)(), (function () { 'use strict'; return this; })());
