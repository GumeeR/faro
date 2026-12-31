console.log([3, 1, 2].sort(), [10, 9, 1].sort(), ['b', 'a', 'C', 'á', 'Z', ''].sort(), [
  undefined, 3, null, undefined, 1,
].sort(), [, 3, , 1, undefined].sort(), [true, false, 'f'].sort(), [[2], [1, 5], [1]].sort(), [-1, -2, 5, 10, 0].sort((a, b) => a - b), [
  'é', 'z', '日', '\u{10000}', '\uffff',
].sort());
const people = [];
for (let i = 0; i < 200; i++) people.push({ k: i * 7919 % 10, i });
people.sort((a, b) => a.k - b.k);
let stable = true;
for (let i = 1; i < 200; i++) if (people[i - 1].k > people[i].k || (people[i - 1].k === people[i].k && people[i - 1].i > people[i].i)) stable = false;
console.log(stable);
for (const size of [1, 2, 3, 10, 22, 23, 32, 33, 64, 65, 100, 1000, 3000]) {
  let seed = size;
  const rnd = () => seed = seed * 16807 % 2147483647;
  const a = Array.from({ length: size }, () => rnd() % (size * 2));
  const b = a.slice().sort((x, y) => x - y);
  let ok = b.every((x, i) => i === 0 || b[i - 1] <= x) && b.length === size && a.reduce((x, y) => x + y) === b.reduce((x, y) => x + y);
  const c = Array.from({ length: size }, (_, i) => i % 5 ? i : -i).sort((x, y) => x - y);
  ok &&= c.every((x, i) => i === 0 || c[i - 1] <= x);
  console.log(size, ok);
}
let calls = [];
[3, 1, 2].sort((a, b) => { calls.push(a + '' + b); return a - b; });
console.log(calls.join());
calls = [];
[5, 4, 3, 2, 1, 0].sort((a, b) => { calls.push(a + '' + b); return a - b; });
console.log(calls.join());
console.log(
  [1, 2, 3].sort(() => 0),
  [1, 2, 3].sort(() => NaN),
  [1, 2, 3].sort((a, b) => b > a),
  [1, 2, 3].sort((a, b) => String(b - a)),
  [3, 2, 1].sort(undefined),
);
for (const bad of [null, 1, 'x', {}]) try { [2, 1].sort(bad); } catch (e) { console.log(e.name, e.message); }
try { [2, 1].sort(() => { throw new Error('dentro'); }); } catch (e) { console.log(e.message); }
const o = { length: 4, 0: 'd', 1: 'b', 3: 'a' };
console.log([].sort.call(o));
const m = [3, 1, 2];
m.sort((a, b) => { m.length = 0; return a - b; });
console.log(m);
console.log([3, 1, 2].toSorted(), [3, , 1].toSorted(), [1, 2, 3].toSorted((a, b) => b - a));
try { [1].toSorted(null); } catch (e) { console.log(e.message); }
