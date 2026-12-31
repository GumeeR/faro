// yield* y await con valores que no se pueden recorrer.
const check = f => {
  const text = String(f).slice(6);
  try {
    console.log(text, '→', f());
  } catch (e) {
    console.log(text, '→', e.name + ':', e.message);
  }
};
const o = { p: 5 };
let n = 5;
const u = undefined;
check(() => { const { [n()]: x } = o; });
check(() => { let x; ({ [n()]: x } = o); });
check(() => { ({ [n()]: 1 }); });
check(() => { ({ [n()]() { } }); });
check(() => { ({ get [n()]() { } }); });
check(() => { ({ a: n() }); });
check(() => { ({ [o.x.y]: 1 }); });
check(() => { ({ [`${n()}`]: 1 }); });
check(() => { ({ [(() => n())()]: 1 }); });
check(() => { (({ [n()]: x }) => x)(o); });
check(() => { ({ ...n() }); });
check(() => { ({ a: { [n()]: 1 } }); });
check(() => { ({ [{ a: n() }]: 1 }); });
check(() => { ({ x: 1, [new n()]: 2 }); });
check(() => { ({ [n`x`]: 2 }); });
check(() => { ({ [n.a.b.c]: 2 }); });
check(() => { ({ [[...n]]: 2 }); });
check(() => { ({ [await_()]: 2 }); });
check(() => { ({ [u.x()]: 2 }); });
check(() => { ({ [1 in n]: 2 }); });
check(() => { ({ [1 instanceof n]: 2 }); });
check(() => { class A { [1 instanceof n] = 2; } });
check(() => { ({ [Symbol() + 1]: 2 }); });
const g = f => { t(f.toString().slice(16, 40), () => { for (const x of f()); }); };
g(function* () { yield* n; });
g(function* () { yield* -n; });
g(function* () { yield* o; });
g(function* () { yield* o.p; });
g(function* () { yield* o.p.q; });
g(function* () { yield* {}; });
g(function* () { yield* { a: 1 }; });
g(function* () { yield* (n); });
g(function* () { yield* 5; });
g(function* () { yield* null; });
g(function* () { yield* undefined; });
g(function* () { yield* u; });
g(function* () { yield* parseInt('5'); });
g(function* () { yield* Math.abs(5); });
g(function* () { yield* new Object(); });
g(function* () { yield* () => 1; });
g(function* () { yield* n + 1; });
g(function* () { yield* n ? 5 : 6; });
g(function* () { yield* o['p']; });
g(function* () { yield* this; });
g(function* () { yield* yield; });
g(function* () { yield* `a${n}`.length; });
g(function* () { yield* typeof n === 5; });
g(function* () { yield* !n; });
g(function* () { yield* n++; });
g(function* () { yield* (1, n); });
g(function* () { yield* n = 6; });
const h = f => {
  (async () => {
    try { for await (const x of f()); } catch (e) { console.log(f.toString().slice(21, 45), e.message); }
  })();
};
h(async function* () { yield* n; });
h(async function* () { yield* -n; });
h(async function* () { yield* o; });
h(async function* () { yield* o.p; });
h(async function* () { yield* {}; });
h(async function* () { yield* parseInt('5'); });
h(async function* () { yield* new Object(); });
h(async function* () { yield* Math.abs(5); });
h(async function* () { yield* (n); });
h(async function* () { yield* null; });
