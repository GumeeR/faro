// El `eval` directo ve las variables de donde está, y sus `var` se quedan allí.
var g = 'global';
function test() {
  var a = 1;
  let b = 2;
  const c = 3;
  console.log(eval('a + b + c'));
  eval('a = 10; b = 20');
  console.log(a, b);
  eval('var created = "sí"; function madeFn() { return a; }');
  console.log(created, madeFn());
  eval('let hidden = 1; const h2 = 2; class H { }');
  console.log(typeof hidden, typeof h2, typeof H);
  try { eval('c = 5'); } catch (e) { console.log(e.name, e.message); }
  console.log(eval('this') === this, eval('arguments.length'), eval('typeof new.target'));
  { let a = 'bloque'; console.log(eval('a')); eval('var fromBlock = a'); }
  console.log(fromBlock);
  console.log(delete created, typeof created);
  console.log(eval('var g = "local"; g'), g, (0, eval)('g'));
}
test(1, 2);
(function () {
  'use strict';
  eval('var s = 1');
  console.log(typeof s);
  console.log(eval('"use strict"; var t = 1; t'), typeof t);
})();
(function () { eval('"use strict"; var u = 1'); console.log(typeof u); })();
const indirect = eval;
(function () {
  var g = 'dentro';
  console.log(eval('g'), indirect('g'), (0, eval)('g'), eval?.('g'), globalThis.eval('g'), [eval][0]('g'));
})();
console.log(eval(5), eval(new String('1+1')) instanceof String, eval(), eval(undefined), eval(null), eval({}.x));
for (const code of [
  '1 +', 'let a; let a;', 'return 1', 'break;', 'var 1x', 'new.target', 'super.x', 'await 1', '({a:1,b})',
  '"use strict"; with({}){}', '{', 'yield 1', 'let let = 1', 'for(;;',
]) {
  try { console.log(code, '→', eval(code)); } catch (e) { console.log(code, '→', e.name + ':', e.message); }
}
(function () { try { let x; eval('var x = 1'); } catch (e) { console.log(e.name, e.message); } })();
(function (p) { eval('var p = "pisado"'); console.log(p, arguments[0]); })('orig');
(function (p = eval('var q = 1; q'), r = typeof q) { console.log(p, r, typeof q); })();
const arrow = () => { const z = 9; return eval('(() => z)()'); };
console.log(arrow());
class A {
  m = 'campo';
  run() { return eval('this.m'); }
  static s = eval('this.name');
  sup() { return eval('super.toString === Object.prototype.toString'); }
  #p = 5;
  priv() { return eval('this.#p'); }
}
console.log(new A().run(), A.s, new A().sup(), new A().priv());
(function () { for (let i = 0; i < 2; i++) eval('var acc = (acc || "") + i'); console.log(acc); })();
(function () { const fn = eval('(function () { return typeof g + g; })'); var g = 'cierra'; console.log(fn()); })();
(function () { eval('eval("var deep = 1")'); console.log(deep); })();
(function () { const f = eval; const o = { eval: x => 'mío ' + x }; with (o) { console.log(eval('1')); } })();
