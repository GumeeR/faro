const o = { a: 1, b: { c: 2 } };
console.log(
  delete o.a, delete o.a, delete o.nada, delete o.b.c, o, delete o['b'], o, delete 5, delete (() => 1), delete o,
  typeof o,
);
var v = 1;
w = 2;
console.log(
  delete v, delete w, typeof w, typeof v, delete noExiste, delete globalThis.v, v, delete Math.PI, delete [].length,
);
const a = [1, 2, 3];
console.log(delete a[1], a, delete a[10], delete a['0'], a.length);
(function () {
  'use strict';
  for (const f of [
    () => delete Math.PI,
    () => delete [].length,
    () => delete Object.freeze([1])[0],
    () => delete null.x,
    () => delete undefined[0],
    () => delete 'abc'[0],
    () => delete 'abc'.x,
    () => delete Object.prototype,
  ]) try { console.log(f()); } catch (e) { console.log(e.name, e.message); }
})();
(function (p) { console.log(delete p, p, delete arguments[0], arguments[0], delete arguments, p); })(1);
const log = [];
delete ({ get x() { log.push('no se lee'); } }).x;
delete (log.push('sí'), o).z;
console.log(log);
const many = {};
for (let i = 0; i < 100; i++) many['k' + i] = i;
for (let i = 0; i < 100; i++) if (i % 10) delete many['k' + i];
console.log(many);
for (let i = 0; i < 5; i++) { many.temp = i; delete many.temp; }
console.log(Object.keys(many).length);
class B { constructor() { this.x = 1; } }
const b = new B();
delete b.x;
b.y = 2;
b.x = 3;
console.log(b);
console.log(delete Symbol.iterator, delete Array.prototype.nada, delete eval('1'));
