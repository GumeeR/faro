// `break` y `continue` con etiqueta, cruzando bucles, bloques, `switch`, `try` y `for…of`.
const out = [];
const say = (...a) => out.push(a.join(''));
const done = name => console.log(name, out.splice(0).join(' '));
outer: for (let i = 0; i < 3; i++) {
  for (let j = 0; j < 3; j++) { if (j === 1) continue outer; if (i === 2) break outer; say(i, j); }
}
done('for');
a: while (true) { b: do { for (; ;) { break b; } } while (true); say('tras b'); break a; }
done('while');
block: { say(1); if (out.length) break block; say(2); }
done('bloque');
x: y: z: for (const i of [1, 2]) { say(i); continue y; }
done('varias etiquetas');
sw: switch (1) { case 1: switch (2) { case 2: break sw; } say('no'); }
done('switch');
loop: for (let i = 0; i < 5; i++) switch (i) { case 1: continue loop; case 3: break loop; default: say(i); }
done('switch en bucle');
fin: for (let i = 0; i < 3; i++) {
  try { if (i === 1) continue fin; if (i === 2) break fin; say('t', i); } finally { say('f', i); }
}
done('finally');
f2: { try { try { break f2; } finally { say('dentro'); } } finally { say('fuera'); } }
done('finally anidados');
f3: for (const i of [1, 2, 3]) { try { say(i); } finally { if (i === 2) break f3; continue f3; } }
done('finally que decide');
const r = (() => { l: try { return 'try'; } finally { break l; } return 'después'; })();
say(r);
done('finally que anula return');
const r2 = (() => { for (const i of [1, 2]) try { return i; } finally { if (i === 1) continue; } return 'fin'; })();
say(r2);
done('continue que anula return');
const closing = n => ({
  [Symbol.iterator]() {
    let i = 0;
    return { next: () => ({ value: i, done: i++ >= n }), return() { say('cerrado'); return {}; } };
  },
});
co: for (const p of closing(3)) for (const q of closing(3)) {
  if (q === 1) continue co;
  if (p === 1) break co;
  say(p, q);
}
done('cierra iteradores');
each: for (const k in { a: 1, b: 2, c: 3 }) {
  for (const m in { x: 1, y: 2 }) { if (m === 'y') continue each; if (k === 'c') break each; say(k, m); }
}
done('for in');
let n = 0;
w: do { n++; if (n < 3) continue w; break w; } while (n < 10);
say(n);
done('do while');
u: if (true) { break u; }
v: { v2: { break v; } }
const w2 = () => { l: { return 5; } };
say(w2());
done('return en etiqueta');
foo: function labelled() { }
say(typeof labelled);
done('función etiquetada');
yield_: await_: for (; ;) break yield_;
say('ok');
done('nombres');
for (const src of [
  'a: a: 1',
  'break x;',
  'x: { continue x; }',
  'while (1) { (() => { break; })() }',
  'x: while (1) { (function () { break x; })() }',
  'a: let b',
  'a: class C { }',
  'a: function* g() { }',
  '"use strict"; a: function f() { }',
  'if (1) a: function f() { }',
  'while (0) a: function f() { }',
  'continue;',
  'break;',
  'x: x2: x: 1',
]) try { (0, eval)(src); say('ok'); } catch (e) { console.log(src, '→', e.name, e.message); }
