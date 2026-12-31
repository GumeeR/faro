const f = n => n < 0 ? 'neg' : n === 0 ? 'cero' : n < 10 ? 'poco' : 'mucho'; console.log([-1, 0, 5, 50].map(f).join());
let a = (1, 2, 3); console.log(a, (a = 5, a + 1)); for (let i = 0, j = 10; i < j; i += 3, j--) console.log(i, j);
console.log(true ? false ? 1 : 2 : 3, false ? 1 : true ? 2 : 3);
const t = true, g = t ? x => x + 1 : x => x - 1;
console.log(g(1), g.name);
var r = (function () { return 1, 2; })();
console.log(r);
console.log(
  (0, eval)('1;;;;'),
  eval('{}'),
  eval('({})'),
  eval('{a:1}'),
  eval('var q = 1'),
  eval('1; if (0) 2;'),
  eval('3; do { 4; break; } while (0)'),
);
console.log(
  eval('5; while (false);'),
  eval('6; switch (1) { case 1: 7; break; }'),
  eval('8; try { 9 } finally { 10 }'),
  eval('l: { 11; break l; 12 }'),
  eval('13; function f() {}'),
  eval('14; class A {}'),
  eval('15; let z = 1;'),
  eval('if (1) {}'),
  eval('16; {}'),
);
console.log(void 0, typeof void 0, void 'x', !void 0, -void 0);
console.log(!0, !1, !'', !'a', !NaN, !null, !{}, !0n, !1n, !!'false');
console.log(
  typeof 1, typeof 'a', typeof true, typeof null, typeof undefined, typeof {}, typeof [], typeof (() => 1),
  typeof class {}, typeof Symbol(), typeof 1n, typeof noExiste, typeof typeof 1,
);
