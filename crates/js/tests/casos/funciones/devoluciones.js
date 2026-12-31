const r = [() => { }, () => { return; }, () => { return undefined; }, () => { return void 0; }, function () { if (0) return 1; }, () => { return
  1; }, () => { { return 'bloque'; } }, () => { for (; ;) return 'bucle'; }, () => {
    while (true) { if (1) return 'while'; }
  }, () => {
    switch (2) { case 2: return 'switch'; }
  }, () => {
    try { return 'try'; } finally { }
  }, () => { l: { return 'etiqueta'; } }, () => { return (1, 2, 3); }, () => { return { a: 1 }; }, () => {
    do return 'do'; while (0);
  }, () => {
    with ({ a: 'with' }) return a;
  }];
console.log(r.map(f => f()));
function early(x) {
  if (x === 1) return 'uno';
  if (x === 2) { return 'dos'; } else if (x === 3) return 'tres';
  return 'otro';
}
console.log([1, 2, 3, 4].map(early));
function nested() { return (function () { return (function () { return 'hondo'; })(); })(); } console.log(nested());
const compose = (...fns) => x => fns.reduceRight((v, f) => f(v), x);
console.log(compose(x => x + 1, x => x * 2)(5));
const memo = f => { const c = {}; return n => c[n] ??= f(n); };
let calls = 0;
const sq = memo(n => (calls++, n * n));
console.log(sq(4), sq(4), sq(5), calls);
function counter() { let n = 0; return { up: () => ++n, down: () => --n, get value() { return n; } }; }
const c1 = counter(), c2 = counter();
c1.up();
c1.up();
c2.down();
console.log(c1.value, c2.value);
const once = f => { let done, v; return (...a) => done ? v : (done = true, v = f(...a)); };
const init = once(x => x * 2);
console.log(init(2), init(100));
const partial = (f, ...a) => (...b) => f(...a, ...b);
console.log(partial(Math.max, 5)(1, 9), partial((...x) => x.join(''), 'a', 'b')('c'));
const pipe = [1, 2, 3].map((n => m => n * m)(10));
console.log(pipe);
function variadic() { return arguments.length ? variadic.call(null, ...[...arguments].slice(1)) + 1 : 0; }
console.log(variadic(1, 2, 3, 4));
console.log((function () { return typeof this; }).call('x'), (function f() { return f === arguments.callee; })());
