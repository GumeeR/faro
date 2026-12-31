// El código de un módulo es estricto, no tiene `this` y sus variables no son del objeto global.
import whatever, { context, arrow, method } from './ayuda.mjs';
import * as help from './ayuda.mjs';
const attempt = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', e.name + ':', e.message); }
};
console.log(this, context(), whatever(), arrow(), method === context, help.context() === undefined);
attempt('variable sin declarar', () => { undeclared = 1; });
attempt('escribir en un import', () => { whatever = 1; });
attempt('escribir en el espacio de nombres', () => { help.arrow = 1; });
attempt('borrar del espacio de nombres', () => delete help.arrow);
attempt('borrar lo que no está', () => delete help.nada);
attempt('definir en el espacio de nombres', () => Object.defineProperty(help, 'arrow', { value: help.arrow }));
attempt('definir otra cosa', () => Object.defineProperty(help, 'arrow', { value: 1 }));
attempt('congelar', () => Object.freeze(help));
attempt('sellar', () => Object.isSealed(Object.seal(help)));
attempt('this de una función', () => (function () { return this; })());
attempt('arguments no se enlaza', () => (function (a) { a = 2; return arguments[0]; })(1));
attempt('borrar una propiedad fija', () => delete Object.freeze({ a: 1 }).a);
var visible = 1;
let hidden = 2;
function declared() {}
console.log(
  'visible' in globalThis, 'hidden' in globalThis, 'declared' in globalThis, typeof visible, hidden, typeof declared,
);
console.log((0, eval)('typeof visible'), eval('typeof visible'), eval('var inner = 5; inner'), typeof inner);
console.log(new Function('return this')() === globalThis, (0, eval)('this') === globalThis);
console.log(
  typeof import.meta,
  import.meta === import.meta,
  Object.getPrototypeOf(import.meta),
  typeof import.meta.url,
);
console.log((() => import.meta)() === import.meta, typeof require, typeof module, typeof exports);
