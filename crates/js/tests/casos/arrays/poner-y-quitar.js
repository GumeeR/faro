const a = [];
console.log(
  a.push(1), a.push(2, 3), a.push(), a.pop(), a.pop(), a.pop(), a.pop(), a.length, a.unshift(1), a.unshift(2, 3),
  a.unshift(), a, a.shift(), a.shift(), a.shift(), a.shift(), a,
);
const q = [];
for (let i = 0; i < 1000; i++) q.push(i);
let s = 0;
while (q.length) s += q.shift() * (q.length % 3);
console.log(s);
for (let i = 0; i < 500; i++) { q.push(i); q.push(-i); if (i % 3) q.shift(); }
console.log(q.length, q[0], q[7], q.at(-1));
for (let i = 0; i < 300; i++) { q.unshift(i); q.pop(); }
console.log(q.length, q[0], q[299], q[300]);
const s1 = [0, 1, 2, 3, 4, 5, 6, 7];
const show = (...x) => { const c = s1.slice(); const r = c.splice(...x); console.log(JSON.stringify(x), r, c); };
show();
show(2);
show(2, 3);
show(2, 0, 'a', 'b');
show(-2);
show(-2, 1);
show(2, 2, 'x');
show(2, 1, 'x', 'y', 'z');
show(100, 1, 'fin');
show(-100, 2);
show(1, -5, 'n');
show(1, undefined);
show(undefined);
show(1, '2');
show(NaN, 1);
show(1.9, 1.9);
const holes = [1, , 3, , 5];
console.log(
  holes.splice(1, 2), holes, holes.shift(), holes, holes.unshift('p'), holes, holes.pop(), holes, holes.reverse(),
);
const o = { length: 2, 0: 'a', 1: 'b' };
console.log(
  [].push.call(o, 'c'), o, [].pop.call(o), o, [].shift.call(o), o, [].unshift.call(o, 'x', 'y'), o,
  [].splice.call(o, 1, 1), o, [].reverse.call(o),
);
const e = {};
console.log([].push.call(e, 1), e, [].pop.call({}), [].shift.call({ length: 0 }), [].pop.call({ length: '3', 2: 'z' }));
const big = { length: 2 ** 53 - 1 };
try { [].push.call(big, 1); } catch (x) { console.log(x.name, x.message); }
console.log([].push.call(big), big.length === 2 ** 53 - 1);
