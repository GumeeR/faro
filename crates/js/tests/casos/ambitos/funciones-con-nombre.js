// El nombre de una expresión de función solo se ve dentro, y no se puede cambiar.
const f = function inner(n) { return n <= 1 ? 1 : n * inner(n - 1); };
console.log(f(5), typeof inner, f.name);
const g = function me() { me = 5; return typeof me; };
console.log(g());
const h = function me() { 'use strict'; me = 5; };
try { h(); } catch (e) { console.log(e.name, e.message); }
console.log((function me() { var me = 1; return me; })(), (function me(me) { return me; })('p'), (function me() {
  function me() { }
  return me.length;
}).name);
console.log((function me() { return (() => me === arguments.callee)(); })());
const K = class Named { static who() { return Named.name; } static change() { Named = 1; } };
console.log(K.who(), typeof Named);
try { K.change(); } catch (e) { console.log(e.name, e.message); }
class L { static me() { return L; } }
const saved = L;
L = null;
console.log(saved.me() === saved, L);
const gen = function* me() { yield typeof me; };
console.log([...gen()]);
const rec = { fact: function fact(n) { return n < 2 ? 1 : n * fact(n - 1); } };
const { fact } = rec;
rec.fact = null;
console.log(fact(4));
console.log((function me() { return eval('typeof me'); })(), (function me() { eval('var me = 2'); return me; })());
(function me() {
  const read = () => typeof me;
  const before = read();
  eval('var me = 2');
  console.log(before, read(), delete me, read());
})();
(function me() { eval('0'); me = 5; console.log(typeof me); })();
(function me() { eval('function me() { return "nueva"; }'); console.log(me()); })();
try { (function me() { 'use strict'; eval('var me = 1'); me = 2; })(); } catch (e) { console.log(e.name, e.message); }
