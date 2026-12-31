// Una función que empieza por un bucle vuelve a pasar por su primera instrucción: los parámetros que faltaban no se pueden borrar otra vez.
let times = 0;
function first(a, b) { for (;;) { if (b === undefined) { b = 0; times++; } b++; if (b > 200) return b; } }
const inner = () => first(1), outer = () => { let n = 0; for (let i = 0; i < 50; i++) n += first(i); return n; };
for (let i = 0; i < 40; i++) { inner(); outer(); [1, 2].map((x) => first(x)); first(); first.call(null, 1); new (class { constructor() { first(1); } })(); }
console.log(times, times === 40 * 56);
function mixed(a, b, c) { do { c = (c ?? 10) + (b ?? 1); a--; Math.abs(a); } while (a > 0); return [a, b, c].join(); }
let last = []; for (let i = 0; i < 300; i++) last = [mixed(5), mixed(5, 2), mixed(5, 2, 3), mixed(5, 2, 3, 4), [5].map((x) => mixed(x))[0]];
console.log(last.join(' | '));
