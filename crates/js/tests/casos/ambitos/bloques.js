// Ámbitos de bloque: `let`, `const`, clases y funciones.
let x = 1;
{
  let x = 2;
  { let x = 3; console.log(x); }
  console.log(x);
}
console.log(x);
if (true) { const x = 'if'; console.log(x); } else { const x = 'else'; }
switch (x) {
  case 1: { let y = 'uno'; console.log(y); }
  case 2: let z = 'dos'; console.log(z); break;
}
try { let t = 1; throw t; } catch (t) { let u = t + 1; console.log(t, u); } finally { let t = 'f'; console.log(t); }
{ class A { static v = 1; } console.log(A.v); }
console.log(typeof A);
{
  console.log(typeof inner, inner());
  function inner() { return 'elevada en su bloque'; }
}
console.log(typeof inner);
(function () {
  'use strict';
  { function hidden() { } }
  console.log(typeof hidden);
  { let a = 1; { console.log(a); var b = a; } }
  console.log(b);
})();
const fns = [];
{ let shared = 0; fns.push(() => ++shared, () => shared); }
fns[0](); fns[0]();
console.log(fns[1]());
label: { let q = 1; if (q) break label; console.log('nunca'); }
{ { { } } } ;
{ let undefined = 5; console.log(undefined); }
{ let a = 1, b = a, c = b + 1; console.log(a, b, c); }
