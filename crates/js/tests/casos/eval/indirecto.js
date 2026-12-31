// `eval` llamado de otra forma que no sea `eval(…)`: se ejecuta en el ámbito global.
const t = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', `${e.name}: ${e.message}`); }
};
var where = 'global'; const geval = eval;
(function () {
  var where = 'local';
  t('directo', () => eval('where'));
  t('variable', () => geval('where'));
  t('coma', () => (0, eval)('where'));
  t('call', () => eval.call(null, 'where'));
  t('propiedad', () => globalThis.eval('where'));
  t('opcional', () => eval?.('where'));
  t('paréntesis', () => (eval)('where'));
  t('array', () => [eval][0]('where'));
  t('this', () => geval('this === globalThis'));
  t('this directo', () => eval('this === undefined'));
  t('ligado', () => eval.bind()('where'));
  t('Reflect', () => Reflect.apply(eval, null, ['where']));
  t('setTimeout de mentira', () => (f => f('where'))(eval));
  t('con with', () => new Function('with ({ eval: x => "falso " + x }) return eval("where")')());
})();
t('declara var', () => {
  geval('var created = 1');
  return [
    typeof created,
    Object.getOwnPropertyDescriptor(globalThis, 'created').configurable,
    delete globalThis.created,
  ].join();
});
t('let no sale', () => {
  geval('let hidden = 1; const h2 = 2; class H3 {}');
  return [typeof hidden, typeof h2, typeof H3].join();
});
t('función', () => { geval('function made() { return where; }'); return [made(), delete globalThis.made].join(); });
t('estricto no declara', () => {
  geval('"use strict"; var strictVar = 1; function strictFn() {}');
  return [typeof strictVar, typeof strictFn].join();
});
t('desde código estricto', () => {
  'use strict';
  geval('var sloppyVar = 1');
  return [typeof sloppyVar, delete globalThis.sloppyVar].join();
});
t('valor', () => [
  geval('1;2;3'),
  geval('{}'),
  geval('({})'),
  geval('if (true) { 5 }'),
  geval('var x9 = 1'),
  geval(''),
  geval('function f9() {}'),
  geval('5; function f8() {}'),
  geval('6; var y9 = 2'),
  geval('7;;;'),
  geval('do { 8; break; } while (0)'),
  geval('L: { 9; break L; }'),
  geval('switch (1) { case 1: 10; }'),
  geval('try { 11 } finally { 12 }'),
  geval('for (var i = 0; i < 3; i++) i;'),
  geval('1; if (0) 2'),
  geval('1; { }'),
  geval('1; for (;0;) ;'),
  geval('1; while (0) ;'),
  geval('1; try { } catch { }'),
  geval('2; class Z9 { }'),
  geval('3; let q9 = 1'),
  geval('"use strict"; 4'),
  geval('5; throw_ => 1') instanceof Function,
].join('|'));
t('lo que no es texto', () => {
  const o = {};
  return [eval(5), eval(o) === o, eval(), eval(new String('1+1')) instanceof String, eval(null), eval(['1'])[0]].join();
});
t('error de sintaxis', () => geval('var 1'));
t('error de sintaxis directo', () => eval('let a; let a;'));
t('new.target', () => eval('new.target'));
t('new.target en función', () => (function () { return eval('new.target'); })());
t('new.target en constructor', () => { function F() { this.r = eval('new.target === F'); } return new F().r; });
t('super', () => eval('super.x'));
t('super en método', () => { const o = { __proto__: { x: 5 }, m() { return eval('super.x'); } }; return o.m(); });
t('super()', () => {
  class A { constructor() { this.a = 1; } }
  class B extends A { constructor() { eval('super()'); } }
  return new B().a;
});
t('return', () => eval('return 1'));
t('await', () => eval('await 1'));
t('yield', () => eval('var yield = 1; yield'));
t('import.meta', () => eval('import.meta'));
t('break', () => { for (; ;) { eval('break'); } });
t('arguments', () => (function () { return eval('arguments.length'); })(1, 2));
t('arguments en flecha', () => (function () { return (() => eval('arguments[1]'))(); })(1, 'dos'));
t('arguments en campo', () => { class C { x = eval('arguments'); } return new C(); });
console.log(typeof eval, eval.length, eval.name, Object.getOwnPropertyDescriptor(globalThis, 'eval').writable);
t('sobrescribir eval', () => {
  const original = eval;
  eval = () => 'otra';
  try { return eval('1'); } finally { eval = original; }
});
t('después', () => eval('1 + 1'));
