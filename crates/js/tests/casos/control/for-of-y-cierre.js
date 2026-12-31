// Un `for…of` que se corta avisa al iterador con `return`.
const make = (n, opts = {}) => {
  let i = 0;
  return {
    log: [],
    [Symbol.iterator]() { return this; },
    next(...a) {
      this.log.push('next' + a.length);
      if (opts.throwAt === i) throw new Error('next');
      return { value: i, done: i++ >= n };
    },
    ...(opts.noReturn ? {} : {
      return(...a) {
        this.log.push('return' + a.length);
        if (opts.returnThrows) throw new Error('return');
        return opts.badReturn ? 5 : {};
      },
    }),
  };
};
const run = (name, it, f) => {
  let r;
  try { r = f(it); } catch (e) { r = 'lanza ' + (e.message ?? e); }
  console.log(name + ':', r, it.log.join());
};
run('completo', make(2), it => { for (const x of it); return 'x'; });
run('break', make(9), it => { for (const x of it) if (x === 1) break; return 'x'; });
run('continue', make(2), it => { for (const x of it) continue; return 'x'; });
run('return', make(9), it => { for (const x of it) return x; });
run('throw', make(9), it => { for (const x of it) throw new Error('cuerpo'); });
run('error en next', make(9, { throwAt: 1 }), it => { for (const x of it); });
run('break con return que lanza', make(9, { returnThrows: true }), it => { for (const x of it) break; });
run('throw con return que lanza', make(9, { returnThrows: true }), it => {
  for (const x of it) throw new Error('cuerpo');
});
run('return no objeto', make(9, { badReturn: true }), it => { for (const x of it) break; });
run('return no objeto con throw', make(9, { badReturn: true }), it => {
  for (const x of it) throw new Error('cuerpo');
});
run('sin return', make(9, { noReturn: true }), it => { for (const x of it) break; return 'x'; });
run('continue exterior', make(9), it => {
  let n = 0;
  fuera: for (const a of [1, 2]) for (const x of it) { n++; continue fuera; }
  return n;
});
run('break etiquetado', make(9), it => { fuera: for (; ;) for (const x of it) break fuera; return 'x'; });
run('desestructurar uno', make(9), it => { const [a] = it; return a; });
run('desestructurar todos', make(1), it => { const [a, b, c] = it; return [a, b, c]; });
run('desestructurar con resto', make(3), it => { const [a, ...r] = it; return [a, r]; });
run('desestructurar vacío', make(3), it => { const [] = it; return 'x'; });
run('desestructurar con error', make(3), it => {
  const [a = 1, b = (() => { throw new Error('def'); })(), c = (() => { throw new Error('def'); })()] = {
    [Symbol.iterator]: () => Object.assign(it, {
      next() { it.log.push('n'); return { value: undefined, done: false }; },
    }),
  };
});
run('spread', make(3), it => [...it].length);
run('Array.from', make(3), it => Array.from(it).length);
run('Map malo', make(3), it => new Map(it));
run('Set', make(3), it => new Set(it).size);
run('Promise.all', make(2), it => typeof Promise.all(it));
run('yield*', make(2), it => [...(function* () { yield* it; })()].join());
run('en try finally', make(9), it => {
  try { for (const x of it) { try { return 'r'; } finally { it.log.push('f'); } } } finally { it.log.push('g'); }
});
run('error en destino', make(9), it => { for (const { a: { b } } of it); });
const bad = [
  { [Symbol.iterator]: () => 5 },
  { [Symbol.iterator]: () => ({}) },
  { [Symbol.iterator]: () => ({ next: () => 5 }) },
  { [Symbol.iterator]: null },
  { [Symbol.iterator]: () => ({ next: 5 }) },
];
for (const b of bad) try { for (const x of b); console.log('ok'); } catch (e) { console.log(e.name, e.message); }
const lazy = {
  [Symbol.iterator]: () => ({
    get next() {
      console.log('se lee next una vez');
      let i = 0;
      return () => ({ done: i++ > 2, get value() { return i; } });
    },
  }),
};
console.log([...lazy]);
