let [a, , b = 'def', ...rest] = [1, 2, undefined, 4, 5];
console.log(a, b, rest);
[a, b] = [b, a];
console.log(a, b);
const [x, [y, [z]] = [1, [2]]] = [0];
console.log(x, y, z);
const [...[p, ...q]] = 'abc';
console.log(p, q);
const [m = 1, n = m + 1, o = n * 2] = [];
console.log(m, n, o);
const [u] = [], [v] = [null], [w = 'no'] = [null];
console.log(u, v, w);
const obj = {};
[obj.a, obj['b'], ...obj.c] = [1, 2, 3, 4];
console.log(obj);
const arr = [1, 2, 3];
[arr[2], arr[0]] = arr;
console.log(arr);
let i = 0;
const l = [];
[l[i++], l[i++], l[i++]] = ['x', 'y', 'z'];
console.log(l, i);
let r;
console.log(r = [a, b] = [7, 8, 9], a, b, r.length);
const [first] = new Map([['k', 'v']]);
console.log(first);
const [c1, c2] = new Set([1]);
console.log(c1, c2);
function f([a, b] = [1, 2], { c = 3 } = {}) { return a + b + c; }
console.log(f(), f([5, 5]), f([1, 1], { c: 1 }));
for (const [k, [v1]] of [['a', [1]], ['b', [2]]]) console.log(k, v1);
console.log((([a, b]) => a + b)('xy'), ((...[a, b]) => b)(1, 2));
const g = function* () { let i = 0; while (true) yield i++; };
const [g0, g1, , g3] = g();
console.log(g0, g1, g3);
for (const [name, f] of Object.entries({
  número: () => { const [a] = 1; },
  undefined: () => { const [a] = undefined; },
  null: () => { let a; [a] = null; },
  objeto: () => { const [a] = {}; },
  anidado: () => { const [[a]] = [null]; },
  función: () => { ([a]) => a; (([a]) => a)(); },
  const: () => { const c = 1;[c] = [2]; },
  defecto: () => { const [a = (() => { throw new Error('def'); })()] = []; },
})) try { f(); console.log(name, 'ok'); } catch (e) { console.log(name + ':', e.name, e.message); }
let fnv;
[fnv = function () { }] = [];
console.log(fnv.name);
let ar;
[ar = () => { }] = [undefined];
console.log(ar.name);
[ar = class { }] = [undefined];
console.log(ar.name);
let e1, e2;
[[e1], { e2 }] = [[1], { e2: 2 }];
console.log(e1, e2);
[(e1), (obj.zz)] = [5, 6];
console.log(e1, obj.zz);
var [d1, d1] = [1, 2];
console.log(d1);
const swap = [1, 2, 3];
[swap[0], swap[1], swap[2]] = [swap[2], swap[0], swap[1]];
console.log(swap);
let fibA = 0, fibB = 1;
for (let i = 0; i < 10; i++)[fibA, fibB] = [fibB, fibA + fibB];
console.log(fibA);
try { [a, b] = [1, (() => { throw 1; })()]; } catch { console.log(a, b); }
const [h1 = 'h', ...h2] = [, 1, , 2];
console.log(h1, h2);
