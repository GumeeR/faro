let out = [];
for (let i = 0; i < 5; i++) { if (i === 1) continue; if (i === 4) break; out.push(i); }
console.log(out.join());
for (var i = 0, j = 10; i < j; i++, j -= 2); console.log(i, j);
for (; ;) { break; } let k = 0; for (; k < 3;) k++; console.log(k); for (k = 0; ; k++) if (k > 4) break; console.log(k);
out = []; let w = 0; while (true) { if (++w > 5) break; if (w % 2) continue; out.push(w); } console.log(out.join());
out = [];
w = 0;
do { if (w === 2) continue; out.push(w); } while (++w < 5);
console.log(out.join());
do w++; while (w < 10)
console.log(w);
a: for (let x = 0; x < 3; x++) {
  b: for (let y = 0; y < 3; y++) { if (y === 1) continue a; if (x === 2) break a; console.log(x, y); }
}
c: { d: { if (w) break c; } console.log('nunca'); }
e: f: g: for (; ;) { break f; }
h: if (1) { break h; }
console.log('fin');
for (const x of 'añ😀') console.log(x);
for (const [k, v] of new Map([['a', 1], ['b', 2]])) console.log(k, v);
for (const x of [1, , 3]) console.log(x);
for (var { p, q = 'q' } of [{ p: 1 }, { p: 2, q: 3 }]) console.log(p, q);
console.log(p, q);
const arr = [1, 2, 3];
for (const x of arr) { if (x < 3) arr.push(x * 10); if (arr.length > 6) break; }
console.log(arr);
const s = new Set([1]);
for (const x of s) if (x < 5) s.add(x + 1);
console.log(s);
const m = new Map([[0, 0]]);
for (const [k] of m) { m.delete(k); if (k < 3) m.set(k + 1, 0); }
console.log(m.size);
const o = {};
for (o.x of [1, 2]);
console.log(o.x);
for ([o.y, o.z = 'z'] of [[1], [2, 3]]);
console.log(o);
let n = 0;
for (let x of [1, 2, 3]) { x *= 2; n += x; }
console.log(n);
for (let async of [1]) console.log(async);
var let_ = 0;
for (let i = 0, n = 3; i < n; i++) let_ += i;
console.log(let_);
let sum = 0;
for (let i = 10; i--;) sum += i;
console.log(sum);
for (let i = 0; i < 3; i++) { let i = 'x'; out.push(i); }
console.log(out.join());
for (const x of []) console.log('nunca');
let z = 0;
while (z++ < 3);
console.log(z);
for (let i = 0, f = () => i; i < 1; i++) console.log(f());
var fnv = 0;
for (var ii in [1, 2]) for (var jj of [ii, ii]) fnv += +jj;
console.log(fnv);
out = [];
for (let i = 0; i < 3; i++, out.push('u' + i)) out.push('c' + i);
console.log(out.join());
let big = 0;
for (let i = 0; i < 100000; i++) { if (i & 1) continue; big += i; }
console.log(big);
for (let i = 2147483645; i < 2147483650; i++) out.push(i);
console.log(out.slice(-5).join());
for (let d = 0; d < 1; d += 0.25) out.push(d);
console.log(out.slice(-4).join());
for (let c = 'a'; c.length < 4; c += 'a') out.push(c);
console.log(out.slice(-3).join());
