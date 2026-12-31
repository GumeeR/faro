const proto = { p: 1, q: 2, oculta: 3 };
const o = Object.create(proto, { propia: { value: 1, enumerable: true }, oculta: { value: 1, enumerable: false } });
o[3] = 1;
o[1] = 1;
o.q = 5;
const keys = [];
for (const k in o) keys.push(k);
console.log(keys.join());
for (const k in null) console.log('nunca');
for (const k in undefined) console.log('nunca');
for (const k in 'ab') console.log(k);
for (const k in 5) console.log('nunca');
for (var k2 in { z: 1 }) ;
console.log(k2);
const d = { a: 1, b: 2, c: 3 };
const seen = [];
for (const k in d) { seen.push(k); delete d.b; d.nueva = 1; }
console.log(seen.join());
const e = { a: 1, b: 2 };
for (const k in e) { Object.setPrototypeOf(e, { heredada: 1 }); console.log(k); }
const target = {};
for (target.x in { u: 1, v: 2 }) console.log(target.x);
let arr = [];
for (arr[arr.length] in { m: 1, n: 2 }) ;
console.log(arr);
for (const [a, b] in { xy: 1, zw: 2 }) console.log(a, b);
for (const { length } in { abc: 1 }) console.log(length);
const fs = [];
for (const k in { a: 1, b: 2 }) fs.push(() => k);
console.log(fs.map(f => f()).join());
lbl: for (const i in { a: 1, b: 2 }) for (const j in { c: 1, d: 2 }) {
  if (j === 'd') continue lbl;
  console.log(i + j);
}
for (var i0 = 5 in {}) ;
console.log(i0);
const px = new Proxy({ a: 1, b: 2 }, {
  ownKeys() { console.log('ownKeys'); return ['b', 'a', 'c']; },
  getOwnPropertyDescriptor(t, k) { console.log('gopd', k); return Reflect.getOwnPropertyDescriptor(t, k); },
  getPrototypeOf() { console.log('proto'); return null; },
});
for (const k in px) console.log(k);
const list = [5, 6];
list.extra = 1;
for (const i in list) console.log(typeof i, i);
class A { x = 1; m() { } }
for (const k in new A()) console.log(k);
