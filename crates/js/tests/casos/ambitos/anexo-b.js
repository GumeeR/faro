// En código no estricto, una función declarada en un bloque también deja una `var` fuera de él.
console.log(typeof f1, typeof f2, typeof f3);
if (true) { function f1() { return 1; } } else { function f2() { return 2; } }
console.log(typeof f1, typeof f2);
{ f3 = 'dentro'; function f3() { } console.log(typeof f3); }
console.log(typeof f3);
{ function f4() { return 'a'; } f4 = null; function f5() { return f4; } }
console.log(f4(), f5());
// Si choca con una `let` de fuera, no sale.
(function () { let g = 'let'; { function g() { } } console.log(g); })();
// Tampoco si choca con un parámetro.
(function (g) { { function g() { } } console.log(g); })('parámetro');
(function (a = 1) { { function h() { return a; } } console.log(typeof h, h()); })();
switch (1) { case 1: function inSwitch() { return 's'; } }
console.log(inSwitch());
try { throw 0; } catch (e) { function inCatch() { return e; } }
console.log(inCatch());
if (1) function bare() { return 'sin llaves'; }
console.log(bare());
lbl: function labelled() { return 'etiquetada'; }
console.log(labelled());
(function () { console.log(typeof later); { function later() { } } console.log(typeof later); })();
(function () { { function twice() { return 1; } } { function twice() { return 2; } } console.log(twice()); })();
(function () { for (let i = 0; i < 2; i++) { function loop() { return i; } } console.log(loop()); })();
(function () { { function* gen() { } async function af() { } } console.log(typeof gen, typeof af); })();
(function () { 'use strict'; { function strict() { } } console.log(typeof strict); })();
try { throw [1]; } catch ([p]) { { function p2() { return p; } } console.log(p2()); }
try { throw 'e'; } catch (e) { var e = 'asigna al parámetro'; console.log(e); }
console.log(e);
(function () { arguments = 5; console.log(arguments); { function arguments() { } } console.log(typeof arguments); })();
