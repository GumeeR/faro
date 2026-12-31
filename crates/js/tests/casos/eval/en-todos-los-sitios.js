// eval directo dentro de cada tipo de función: qué ve, qué declara y qué no se le permite.
const attempt = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', e.name + ':', e.message); }
};
var x = 'global';
attempt('en una función', () => (function (a) { var b = 2; return eval('a + b + (typeof arguments)'); })(1));
attempt('en una flecha', () => (function () { return (() => eval('arguments.length'))(); })(1, 2));
attempt('declara en la función', () => (function () {
  eval('var y = 1; function g() { return y; }');
  y++;
  return [y, g()];
})());
attempt('declara en una flecha', () => (() => { eval('var y = 1'); return typeof y; })());
attempt('no sale del estricto', () => (function () { 'use strict'; eval('var y = 1'); return typeof y; })());
attempt('ni del suyo propio', () => (function () { eval('"use strict"; var y = 1'); return typeof y; })());
attempt('let y class son suyos', () => (function () {
  return [eval('let y = 1; class K {} y'), typeof y, typeof K];
})());
attempt('tapa y destapa', () => (function () {
  const before = x;
  eval('var x = "local"');
  const during = x;
  delete x;
  return [before, during, x];
})());
attempt('choca con un let', () => { let z = 1; return eval('var z = 2'); });
attempt('choca con un let de fuera del bloque', () => { let z = 1; { return eval('var z = 2'); } });
attempt('no choca con un parámetro', () => (function (z) { eval('var z = 2'); return z; })(1));
attempt('cambia una variable capturada', () => { let n = 1; const get = () => n; eval('n = 5'); return get(); });
attempt('crea un cierre', () => { let n = 1; const f = eval('() => n++'); f(); return [f(), n]; });
attempt('new.target', () => { function F() { this.t = eval('new.target') === F; } return new F().t; });
attempt('new.target fuera', () => (0, eval)('new.target'));
attempt('super en un método', () => ({
  __proto__: { m() { return 'de arriba'; } },
  m() { return eval('super.m()'); },
}).m());
attempt('super en una función', () => (function () { return eval('super.x'); })());
attempt('super()', () => {
  class A { constructor() { this.a = 1; } }
  class B extends A { constructor() { eval('super()'); this.b = this.a + 1; } }
  return new B();
});
attempt('super() en una flecha', () => {
  class A {}
  class B extends A { constructor() { (() => eval('super()'))(); } }
  return new B() instanceof B;
});
attempt('en un campo', () => new (class { a = 5; b = eval('this.a + 1'); c = eval('typeof arguments'); })().b);
attempt('arguments en un campo', () => new (class { c = eval('arguments'); })().c);
attempt('nombre privado', () => {
  class A { #p = 'secreto'; read() { return eval('this.#p'); } has(o) { return eval('#p in o'); } }
  return [new A().read(), new A().has({})];
});
attempt('nombre privado fuera', () => eval('({}).#p'));
attempt('en un generador', () => {
  function* g() { eval('var k = 1'); yield k; k++; yield eval('k'); }
  return [...g()];
});
attempt('yield dentro', () => { function* g() { eval('yield 1'); } return [...g()]; });
attempt('return dentro', () => eval('return 1'));
attempt('break dentro', () => { for (;;) eval('break'); });
attempt('await como nombre', () => eval('var await = 3; await'));
attempt('en un valor por defecto', () => (function (a, b = eval('a * 2')) { return b; })(4));
attempt('en un bloque', () => { { let i = 7; { return eval('i'); } } });
attempt('en un bucle', () => {
  const fs = [];
  for (let i = 0; i < 3; i++) eval('fs.push(() => i)');
  return fs.map(f => f());
});
attempt('en un catch', () => { try { throw 1; } catch (e) { eval('var e = 2'); return e; } });
attempt('en un with', () => { with ({ w: 1 }) { eval('var w = 5'); return w; } });
attempt('dentro de otro', () => (function () { var q = 1; return eval('var q = 2; eval("var q = q + 1; q")') + q; })());
attempt('sin texto', () => { const o = {}; return [eval(o) === o, eval(), eval(5), typeof eval(new String('1'))]; });
attempt('con propagación', () => { let v = 'local'; return [eval(...['v']), eval('v', 'x')]; });
attempt('con otro nombre es indirecto', () => {
  let x = 'local';
  const e = eval;
  return [e('x'), eval('x'), (0, eval)('x'), eval?.('x'), (eval)('x'), window(eval, 'x')];
});
function window(f, code) { return f(code); }
attempt('un eval que no es eval', () => { const eval = code => 'falso ' + code; return eval('x'); });
attempt('valor de las sentencias', () => [
  '1;;', 'if (0) 1', '1; if (1) {}', 'do { 2; break; } while (0)', '3; var a = 1', '4; function f() {}',
  'try { 5 } finally { 6 }', 'L: { 7; break L; }', 'switch (1) { case 1: 8; }', '9; {}', '({a: 1}).a', '{a: 1}',
  'for (var i = 0; i < 2; i++) i', '10; while (0);', 'with ({}) 11', '12; let q = 1', '13; class C {}',
].map(c => eval(c)));
attempt('mal escrito', () => eval('a b'));
attempt('la traza', () => {
  try { eval('\n\nnull.x'); } catch (e) { return e.stack.split('\n')[1].includes('<anonymous>:3'); }
});
