// Cada vuelta de un `for (let …)` tiene sus propias variables.
const run = fns => fns.map(f => f()).join();
let fns = [];
for (let i = 0; i < 3; i++) fns.push(() => i);
console.log(run(fns));
fns = [];
for (var v = 0; v < 3; v++) fns.push(() => v);
console.log(run(fns));
fns = [];
for (let i = 0; i < 3; i++) { fns.push(() => i); i += 0; fns.push(() => i++); }
console.log(run(fns), run(fns));
fns = [];
for (let i = 0, step = () => i++; i < 3; step()) { fns.push(() => i); if (fns.length > 5) break; }
console.log(run(fns));
fns = [];
for (let i = 0, get = () => i; i < 3; i++) fns.push(get);
console.log(run(fns));
fns = [];
for (let i = 0; fns.push(() => 'c' + i), i < 2; fns.push(() => 'u' + i), i++) fns.push(() => 'b' + i);
console.log(run(fns));
fns = [];
for (const x of [1, 2, 3]) { let twice = x * 2; fns.push(() => x + twice); }
console.log(run(fns));
fns = [];
for (const [k, n] of Object.entries({ a: 1, b: 2 })) fns.push(() => k + n);
console.log(run(fns));
fns = [];
let w = 0;
while (w < 3) { const c = w * 10; fns.push(() => c + w); w++; }
console.log(run(fns));
fns = [];
let d = 0;
do { let e = d; fns.push(() => e); } while (++d < 3);
console.log(run(fns));
fns = [];
outer: for (let i = 0; i < 3; i++) {
  for (let j = 0; j < 3; j++) {
    if (j === 1) continue outer;
    fns.push(() => `${i}${j}`);
  }
}
console.log(run(fns));
const counters = [];
for (let i = 0; i < 2; i++) counters.push({ inc: () => ++i, get: () => i });
counters[0].inc();
console.log(counters.map(c => c.get()).join());
for (let i = 0; i < 1; i++) { let i = 'tapa'; console.log(i); }
for (let i = 0, n = 2; i < n; ++i) { var last = i; }
console.log(last);
