// `caller` y `arguments`, que solo dan las funciones no estrictas.
const attempt = (name, f) => { try { console.log(name, f()); } catch (e) { console.log(name, e.name, e.message); } };
attempt('nativa', () => Math.max.caller);
attempt('con bind', () => (function () { }).bind().caller);
attempt('clase', () => (class { }).caller);
attempt('método', () => ({ m() { } }).m.caller);
attempt('flecha', () => (() => { }).arguments);
attempt('generadora', () => (function* () { }).arguments);
attempt('proxy', () => new Proxy(function () { }, {}).caller);
attempt('prototipo', () => Function.prototype.caller);
function who() { return who.caller; }
const arrow = () => who();
attempt('desde una flecha', arrow);
function strict() { 'use strict'; return who(); }
attempt('desde una estricta', strict);
attempt('desde una nativa', () => [1].map(who));
attempt('sin llamar', () => who.caller);
function recursive(n) { return n ? recursive(n - 1) : recursive.caller === recursive; }
attempt('recursiva', () => recursive(2));
attempt('desde eval', () => { function inner() { return eval('who()'); } return inner() === inner; });
attempt('constructor', () => {
  function F() { this.c = F.caller; }
  function G() { return new F().c; }
  return G() === G;
});
function args(x) { x = 9; arguments[1] = 'z'; return args.arguments; }
attempt('argumentos', () => args(1, 2, 3));
attempt('longitud', () => { function f() { return f.arguments.length; } return f(1, 2); });
attempt('fuera', () => args.arguments);
attempt('escribir', () => { who.caller = 5; who.arguments = 6; return [who.caller, who.arguments, Object.keys(who)]; });
