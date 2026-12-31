// Los valores por defecto tienen su propio ámbito, entre el de fuera y el del cuerpo.
var x = 'global';
function a(p = x, q = () => p) { var x = 'cuerpo'; p = 'cambiado'; return [p, q(), x]; }
console.log(a());
function b(p, q = () => p) { var p; const before = p; p = 'cuerpo'; return [before, p, q()]; }
console.log(b('arg'));
function c(p, q = p * 2, r = p + q) { return [p, q, r]; }
console.log(c(1), c(1, 1), c(1, undefined, null), c.length);
let calls = 0;
const next = () => ++calls;
function d(n = next()) { return n; }
console.log(d(), d(), d(5), d(undefined), calls);
console.log(((a, b = 1, c) => 0).length, ((...r) => 0).length, (({ a }, [b]) => 0).length, ((a = 1) => 0).length);
function e({ m = 1, n: { o = 2 } = {}, ...rest } = {}, [first, , third = 'tercero', ...others] = 'abcdef') {
  return [m, o, rest, first, third, others];
}
console.log(e(), e({ m: 5, n: { o: 6 }, k: 7 }, [1, 2, undefined, 4]));
function f(a, b = eval('typeof c'), c = 1) { return b; }
try { console.log(f(1)); } catch (err) { console.log(err.name, err.message); }
function g(fn = () => typeof inner) { var inner = 1; return fn(); }
console.log(g());
function h(a, b = this.k, c = arguments.length, d = new.target) { return [b, c, d]; }
console.log(h.call({ k: 'this' }, 1));
function i(a = (() => { throw new Error('por defecto'); })()) { }
try { i(); } catch (err) { console.log(err.message); }
i(1);
const o = { m(a = super.toString === Object.prototype.toString) { return a; } };
console.log(o.m());
function j(a, ...rest) { rest.push('más'); return [rest.length, arguments.length]; }
console.log(j(1), j(1, 2, 3));
function k(...[p, q = 'q']) { return [p, q]; }
console.log(k(1), k(1, 2));
function l(a = 1) { var a; return a; }
console.log(l(), l(2));
function m(a = 1, b = function () { return a; }) { function a2() { return a; } a = 5; return [b(), a2()]; }
console.log(m());
console.log((function (a, b) { return a; }).call(null), ((a, b) => b)(1));
