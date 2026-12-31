// Expresiones condicionales y lógicas citadas en un error.
const check = f => {
  const text = String(f).slice(6);
  try {
    console.log(text, '→', f());
  } catch (e) {
    console.log(text, '→', e.name + ':', e.message);
  }
};
let n = 5, o = {}, u;
check(() => { [n ? 1 : 2](); });
check(() => { [(n ? 1 : 2)](); });
check(() => { [(1 ? 1 : 2)](); });
check(() => { [(n ? 'x' : n)](); });
check(() => { [(n && 1)](); });
check(() => { [(n ? 1 : 2), 3](); });
check(() => { [[(n ? 1 : 2)]](); });
check(() => { const { x: [a] } = [(n ? 1 : 2)]; });
check(() => { [('a' ? n : 2)](); });
check(() => { [('a' ? 1 : 2)](); });
check(() => { [(null ? [1] : { x: 1 })](); });
check(() => { [() => 1](); });
check(() => { [(() => 1)](); });
check(() => { [function () { }](); });
check(() => { [class { }](); });
check(() => { [class { x = 1; }](); });
check(() => { [class { static x = 1; }](); });
check(() => { [class { static { } }](); });
check(() => { [class extends Object { }](); });
check(() => { [class { [n]() { } }](); });
check(() => { [class { m() { } }](); });
check(() => { [class { x() { } y() { } }](); });
check(() => { [class { x = 1; y = 2; }](); });
check(() => { [class { #x = 1; #m() { } }](); });
check(() => { [class { static x = 1; static y() { } }](); });
check(() => { (class extends Object { m() { } })(); });
check(() => { (class { m() { } }).x(); });
check(() => { (class extends n { }); });
check(() => { (class { constructor() { } m() { } }).x(); });
check(() => { (class A { m() { } }).x(); });
check(() => { (n != 5)(); });
check(() => { (n !== 5)(); });
check(() => { (!(n !== 5))(); });
check(() => { (n == 5)(); });
check(() => { (n != 5 != 6)(); });
check(() => { (n instanceof Object)(); });
check(() => { (!(n instanceof Object))(); });
check(() => { [n != 5](); });
check(() => { (n != 5).x(); });
check(() => { (n + (n != 5))(); });
check(() => { (n + (n == 5))(); });
