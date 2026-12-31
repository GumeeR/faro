// Cómo aparece una función dentro de la expresión que cita un error.
const check = f => {
  const text = String(f).slice(6);
  try {
    console.log(text, '→', f());
  } catch (e) {
    console.log(text, '→', e.name + ':', e.message);
  }
};
let n = 5, o = {}, u;
check(() => { (function () { 1; 2; 3; })().x(); });
check(() => { (function () { })()(); });
check(() => { (() => { 1; 2; })()(); });
check(() => { (() => 1)()(); });
check(() => { (function* () { 1; 2; })()(); });
check(() => { (function* () { })()(); });
check(() => { (async () => { 1; 2; })()(); });
check(() => { (async function () { })()(); });
check(() => { (async function* () { 1; })()(); });
check(() => { (function () { 'use strict'; 1; })()(); });
check(() => { (function () { function g() { } 1; })()(); });
check(() => { (function () { var a; })()(); });
check(() => { (function () { var a = 1, b = 2; })()(); });
check(() => { (function () { let a = 1; const b = 2; })()(); });
check(() => { (function () { if (1) { 2; 3; } })()(); });
check(() => { (function (a = 1) { 2; })()(); });
check(() => { (function ({ a }) { 2; })({})(); });
check(() => { (function (...a) { 2; })({})(); });
check(() => { [function () { 1; 2; }](); });
check(() => { (function () { 1; 2; }).x(); });
check(() => { (function () { ; ; })()(); });
check(() => { (function () { class A { } })()(); });
check(() => { (function () { return 1; 2; })()(); });
check(() => { (function () { for (; 0;) { 1; } })()(); });
check(() => { (() => { })()(); });
check(() => { (function () { {} })()(); });
check(() => { (function () { let a; })()(); });
check(() => { (function () { a: 1; })()(); });
check(() => { (function () { try { } catch { } })()(); });
check(() => { (function () { switch (1) { } })()(); });
check(() => { ({ m() { 1; 2; } }).m()(); });
check(() => { ({ m: function () { 1; 2; } }).x(); });
check(() => { ((a, b) => { 1; 2; }).x(); });
check(() => { (async () => 5)()(); });
check(() => { (function () { arguments; 1; })()(); });
check(() => { (function f() { f; 1; })()(); });
check(() => { (function () { var { a } = o; })()(); });
check(() => { (function () { var a; var b = 1; let c, d; })()(); });
