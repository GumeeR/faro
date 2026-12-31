// Generadores que guardan muchas cosas vivas mientras están parados.
function* many(a, b) {
  let c = a + b, d = [c], e = { d };
  const f = () => c;
  yield c;
  c++;
  yield f();
  { let c = 'tapa'; yield c; const h = () => c; yield h(); }
  for (const x of d) for (let i = 0; i < 2; i++) { yield [x, i, e.d === d]; }
  const [g, ...r] = yield 'dame';
  yield { g, r };
  switch (yield 'sw') { case 1: yield 'uno'; break; default: yield 'otro'; }
  try { yield 't'; throw 'x'; } catch (q) { yield q; }
  with_: { yield 'l'; break with_; }
  return [a, b, c, d, f()];
}
const it = many(1, 2);
console.log(Array.from([undefined, , , , , , , [7, 8, 9], , 1], v => it.next(v)));
console.log([...it]);
const gens = Array.from({ length: 5 }, (_, i) => (function* () { let s = i; while (true) s += yield s; })());
gens.forEach(g => g.next());
for (let k = 1; k < 4; k++) console.log(gens.map(g => g.next(k).value).join());
function* pingpong(name, other) {
  for (let i = 0; i < 3; i++) { const m = yield `${name}${i}`; if (m) console.log(name, 'oye', m); }
}
const p = pingpong('p'), q = pingpong('q');
let m = p.next().value;
for (let r = q.next(); !r.done;) { m = p.next(r.value).value; r = q.next(m); }
const tasks = [];
const schedule = g => tasks.push(g);
schedule((function* () { for (const x of 'abc') { console.log(x); yield; } })());
schedule((function* () { for (const x of '12') { console.log(x); yield; } })());
while (tasks.length) { const t = tasks.shift(); if (!t.next().done) tasks.push(t); }
function* args() { yield arguments.length; yield arguments[0]; arguments[0] = 'z'; yield arguments[0]; }
console.log([...args('a', 'b')]);
const self = {
  n: 5,
  *g() { yield this.n; yield (() => this.n + 1)(); yield super.toString === Object.prototype.toString; },
};
console.log([...self.g()]);
function* tpl() { return `${yield 1}-${yield 2}`; }
const tt = tpl();
tt.next();
tt.next('a');
console.log(tt.next('b'));
function* objs() { return { a: yield 1, [yield 2]: yield 3, ...yield 4 }; }
const oo = objs();
oo.next();
oo.next('A');
oo.next('k');
oo.next('K');
console.log(oo.next({ s: 1 }));
function* call() { return Math.max(yield 1, yield 2, ...(yield 3)); }
const cc = call();
cc.next();
cc.next(5);
cc.next(9);
console.log(cc.next([1, 20]));
function* cls() { return class { [yield 'k'] = 1; static s = 2; }; }
const kk = cls();
kk.next();
console.log(new (kk.next('campo').value)());
function* optional() { return (yield 1)?.[yield 2] ?? (yield 3); }
const op = optional();
op.next();
op.next({ a: null });
op.next('a');
console.log(op.next('def'));
