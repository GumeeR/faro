// Las propiedades `caller` y `arguments` de las funciones no estrictas.
function n() { }
console.log(
  Object.getOwnPropertyNames(n),
  Object.getOwnPropertyDescriptor(n, 'caller'),
  Object.getOwnPropertyDescriptor(n, 'arguments'),
);
console.log(n.caller, n.arguments);
function who() { return who.caller; }
function calls() { return who(); }
console.log(calls());
function args() { return args.arguments; }
console.log(args(1, 2));
n.caller = 1;
console.log(n.caller, delete n.caller, Object.getOwnPropertyNames(n));
console.log(
  Object.getOwnPropertyNames(Function.prototype),
  Object.getOwnPropertyDescriptor(Function.prototype, 'caller'),
);
console.log(
  Object.getOwnPropertyNames(new Function()),
  Object.getOwnPropertyNames({ m() { } }.m),
  Object.getOwnPropertyNames(async function () { }),
  Object.getOwnPropertyNames(function () { 'use strict'; }),
  Object.getOwnPropertyNames(() => { }),
  Object.getOwnPropertyNames(function () { }),
);
try { (() => { }).caller; } catch (e) { console.log(e.message); }
try { ({ m() { } }).m.caller; } catch (e) { console.log(e.message); }
try { (function* () { }).caller; } catch (e) { console.log(e.message); }
