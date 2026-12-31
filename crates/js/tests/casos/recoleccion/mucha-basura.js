// Cientos de miles de ciclos sin llamar a `gc`: el motor tiene que soltarlos solo, sin tocar lo vivo.
const keep = []; let total = 0;
for (let i = 0; i < 100000; i++) {
  const a = { i, data: [i, i + 1] }, b = { a, f: () => a };
  a.b = b;
  if (i % 4000 === 0) keep.push(a);
}
for (const a of keep) total += a.b.f().data[1];
console.log(keep.length, total, keep.every(a => a.b.a === a && a.b.f() === a));
const nodes = [];
for (let i = 0; i < 1000; i++) nodes.push({ links: new Set(), id: i });
for (let i = 0; i < 1000; i++) for (const j of [i * 7 % 1000, i * 13 % 1000, (i + 1) % 1000]) {
  nodes[i].links.add(nodes[j]);
  nodes[j].links.add(nodes[i]);
}
const seen = new Set([nodes[0]]), queue = [nodes[0]];
while (queue.length) for (const next of queue.shift().links) if (!seen.has(next)) { seen.add(next); queue.push(next); }
console.log(seen.size);
// Una lista enlazada muy larga: soltarla no puede agotar la pila.
let list = null;
for (let i = 0; i < 8e4; i++) list = { next: list, i };
let n = 0;
for (let x = list; x; x = x.next) n++;
console.log(n);
list = null;
let nested = [];
for (let i = 0; i < 5e4; i++) nested = [nested];
nested = null;
let closure = () => 0;
for (let i = 0; i < 3e4; i++) { const inner = closure; closure = () => inner; }
closure = null;
let chain = new Map();
for (let i = 0; i < 3e4; i++) chain = new Map([[1, chain]]);
chain = null;
let rope = 'a';
for (let i = 0; i < 2e5; i++) rope += 'b';
console.log(rope.length);
let promise = Promise.resolve();
for (let i = 0; i < 2e4; i++) promise = promise.then(() => i);
promise.then(v => console.log('última', v));
let scope = null;
for (let i = 0; i < 3e4; i++) { const previous = scope; scope = { get: () => previous }; }
scope = null;
console.log('fin');
