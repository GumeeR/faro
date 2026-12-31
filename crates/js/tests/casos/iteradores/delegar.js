// `yield*` pasa `next`, `throw` y `return` al iterador de dentro.
const log = [];
const inner = (opts = {}) => ({
  [Symbol.iterator]() { return this; },
  next(v) { log.push('next ' + v); return { value: 'n' + v, done: v === 'fin' }; },
  ...(opts.t ? { throw(v) { log.push('throw ' + v); return { value: 't' + v, done: opts.t === 'done' }; } } : {}),
  ...(opts.r ? {
    return(v) { log.push('return ' + v); return opts.r === 'bad' ? 1 : { value: 'r' + v, done: opts.r === 'done' }; },
  } : {}),
});
function* outer(i) {
  try {
    const r = yield* i;
    log.push('resultado ' + r);
    return 'o' + r;
  } catch (e) { log.push('error ' + (e.message ?? e)); return 'capturado'; } finally { log.push('finally'); }
}
const flush = () => log.splice(0).join(', ');
let g = outer(inner());
console.log(g.next('primero'), g.next(1), g.next('fin'), flush());
g = outer(inner({ t: 'more' }));
g.next();
console.log(g.throw('e'), g.next(2), flush());
g = outer(inner({ t: 'done' }));
g.next();
console.log(g.throw('e'), flush());
g = outer(inner());
g.next();
console.log(g.throw('e'), flush());
g = outer(inner({ r: 'done' }));
g.next();
console.log(g.throw('e'), flush());
g = outer(inner({ r: 'done' }));
g.next();
console.log(g.return('x'), flush());
g = outer(inner({ r: 'more' }));
g.next();
console.log(g.return('x'), g.next(3), flush());
g = outer(inner());
g.next();
console.log(g.return('x'), flush());
g = outer(inner({ r: 'bad' }));
g.next();
console.log(g.return('x'), flush());
g = outer({ [Symbol.iterator]: () => ({ next: () => 5 }) });
console.log(g.next(), flush());
g = outer(5);
console.log(g.next(), flush());
g = outer({
  [Symbol.iterator]: () => ({ get next() { log.push('leer next'); return () => ({ done: false, value: 1 }); } }),
});
g.next();
g.next();
console.log(flush());
const passthrough = { extra: 1, value: 'v', done: false };
g = (function* () { yield* { [Symbol.iterator]: () => ({ next: () => passthrough }) }; })();
console.log(g.next() === passthrough);
function* a() { try { yield 1; yield 2; } catch (e) { yield 'a ' + e; } finally { log.push('fin a'); } }
function* b() { yield 'b'; yield* a(); yield 'b2'; }
g = b();
console.log(g.next(), g.next(), g.throw('E'), g.next(), g.next(), flush());
g = b();
g.next();
g.next();
console.log(g.return('R'), flush(), g.next());
function* tree(n) { if (!n) return; yield* tree(n.l); yield n.v; yield* tree(n.r); }
console.log([...tree({ v: 4, l: { v: 2, l: { v: 1 }, r: { v: 3 } }, r: { v: 6, l: { v: 5 } } })].join());
const flat = function* (x) { if (Array.isArray(x)) for (const y of x) yield* flat(y); else yield x; };
console.log([...flat([1, [2, [3, [4]], 5]])]);
