const n = 100000;
const a = [];
for (let i = 0; i < n; i++) a[i] = (i * 7919) % n;
console.log(a.length, a[n - 1]);
const s = a.slice().sort((x, y) => x - y);
console.log(s[0], s[500], s[n - 1]);
console.log(
  a.reduce((x, y) => x + y),
  a.filter(x => x % 1000 === 0).length,
  a.map(x => x * 2).indexOf(4),
  Math.max(...a.slice(0, 50000)),
  Math.max.apply(null, a),
);
const m = Array.from({ length: 300 }, (_, i) => Array.from({ length: 300 }, (_, j) => i * j));
let t = 0;
for (let i = 0; i < 300; i++) for (let j = 0; j < 300; j++) t += m[j][i];
console.log(t);
const str = a.join(',');
console.log(str.length, str.split(',').length, String.fromCharCode(...Array(50000).fill(65)).length);
const sieve = new Array(20000).fill(true);
let count = 0;
for (let i = 2; i < 20000; i++) if (sieve[i]) { count++; for (let j = i * i; j < 20000; j += i) sieve[j] = false; }
console.log(count);
const deep = [];
let cur = deep;
for (let i = 0; i < 1000; i++) { const x = []; cur.push(x); cur = x; }
console.log(deep.flat(Infinity).length, JSON.stringify(deep).length);
