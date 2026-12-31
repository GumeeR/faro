function* g() {
  const x = yield 1;
  console.log('recibido', x);
  try { yield x * 2; } catch (e) {
    console.log('capturado', e);
    yield 'tras el error';
  } finally { console.log('finally'); }
  return 'fin';
}
let it = g();
console.log(it.next('ignorado'), it.next(5), it.throw('error'), it.next(), it.next());
it = g();
console.log(it.return('pronto'), it.next());
it = g();
it.next();
it.next(1);
console.log(it.return('r'), it.next());
it = g();
try { it.throw(new Error('sin empezar')); } catch (e) { console.log(e.message); }
console.log(it.next());
function* inf() { let i = 0; while (true) { const cmd = yield i++; if (cmd === 'reset') i = 0; } }
const c = inf();
console.log(c.next().value, c.next().value, c.next('reset').value, c.next().value);
function* fib() { let [a, b] = [0, 1]; for (; ;) { yield a;[a, b] = [b, a + b]; } }
const out = [];
for (const x of fib()) { if (x > 50) break; out.push(x); }
console.log(out);
function* fin() { try { yield 1; yield 2; } finally { yield 'limpieza'; console.log('cerrado'); } }
it = fin();
it.next();
console.log(it.return('r'), it.next(), it.next());
it = fin();
it.next();
console.log(it.throw === Object.getPrototypeOf(Object.getPrototypeOf(it)).throw || typeof it.throw);
try { it.throw(1); console.log(it.next()); } catch (e) { console.log('lanza', e); }
function* ret() { try { return 'a'; } finally { return 'b'; } }
console.log(ret().next());
function* swallow() { while (true) try { yield 'v'; } catch (e) { yield 'c' + e; } finally { if (0) return; } }
it = swallow();
console.log(it.next(), it.throw(1), it.next(), it.throw(2));
function* running() { try { me.next(); } catch (e) { yield e.name + ': ' + e.message; } }
const me = running();
console.log(me.next().value);
function* args(a, b = a * 2, ...r) { yield* [a, b, r, arguments.length]; }
console.log([...args(1)], [...args(1, 2, 3, 4)]);
const o = { *m() { yield this.v; }, v: 'this', *['calc' + 1]() { yield 2; } };
console.log(o.m().next().value, [...o.calc1()]);
class K { *[Symbol.iterator]() { yield* this.items; } items = [1, 2]; static *s() { yield 's'; } }
console.log([...new K()], [...K.s()]);
console.log(Object.prototype.toString.call(g()), g() instanceof g, typeof g().next, g().next.length, String(g()));
const lazy = [];
function* side() { lazy.push('cuerpo'); yield; }
const s = side();
console.log(lazy.length);
s.next();
console.log(lazy.length);
function* bad(x = (() => { throw new Error('en parámetro'); })()) { }
try { bad(); } catch (e) { console.log(e.message); }
function* expr() {
  const r = [yield 1, yield 2];
  console.log(r);
  const t = (yield 3) + (yield 4);
  console.log(t);
  if (yield 5) console.log('sí');
  return yield yield 6;
}
it = expr();
for (const v of [undefined, 'a', 'b', 10, 20, true, 'x', 'y']) console.log(it.next(v));
function* prec() { yield 1 + 1; yield (1, 2); yield* [3]; yield; const f = yield () => 1; }
console.log([...prec()].map(String));
function* loop() { for (let i = 0; i < 3; i++) yield () => i; }
console.log([...loop()].map(f => f()));
console.log([
  ...(function* () {
    yield* 'añ';
    yield* new Set([1]);
    yield* (function* () { yield 'g'; return 'ignorado'; })();
    const r = yield* (function* () { return 'devuelto'; })();
    yield r;
  })(),
]);
function* deep(n) { if (n) yield* deep(n - 1); yield n; }
console.log([...deep(50)].length);
const big = (function* () { for (let i = 0; i < 100000; i++) yield i; })();
let t = 0;
for (const x of big) t += x;
console.log(t);
