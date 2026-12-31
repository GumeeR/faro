// break, continue, return y throw que atraviesan uno o varios finally, y otros que los sustituyen.
const log = [];
const run = (name, f) => {
  let out;
  try { out = 'devuelve ' + String(f()); } catch (e) { out = 'lanza ' + e; }
  console.log(name + ':', out, '|', log.join(' '));
  log.length = 0;
};
const say = x => { log.push(x); return x; };
run('return con finally', () => { try { return say('try'); } finally { say('finally'); } });
run('finally sustituye el return', () => { try { return say('try'); } finally { return say('finally'); } });
run('finally tapa un throw', () => { try { throw 'error'; } finally { return say('finally'); } });
run('throw en finally', () => { try { return say('try'); } finally { throw 'de finally'; } });
run('tres niveles', () => {
  try { try { try { return say(1); } finally { say(2); } } finally { say(3); } } finally { say(4); }
});
run('break tapa un throw', () => { for (;;) { try { throw 'perdido'; } finally { break; } } return say('sigue'); });
run('continue tapa un return', () => {
  let n = 0;
  while (n < 3) { try { n++; return 'no'; } finally { if (n < 3) continue; } }
  return n;
});
run('break a otra etiqueta', () => {
  a: for (const x of [1, 2]) {
    b: for (const y of [1, 2]) {
      try { if (y === 2) continue a; say(`${x}${y}`); } finally { say('f'); if (x === 2) break a; }
    }
  }
  return 'fin';
});
run('etiqueta en un bloque', () => {
  fuera: { try { break fuera; } finally { say('f'); } say('no'); }
  return say('después');
});
run('break desde catch', () => {
  for (const x of [1, 2, 3]) { try { throw x; } catch (e) { if (e === 2) break; say(e); } finally { say('f' + x); } }
  return 'fin';
});
run('return desde catch con finally', () => {
  try { throw 'a'; } catch (e) { return say('catch ' + e); } finally { say('finally'); }
});
run('throw desde catch con finally', () => {
  try {
    try { throw 'a'; } catch (e) { throw e + 'b'; } finally { say('f1'); }
  } catch (e) { return say(e); } finally { say('f2'); }
});
run('el valor del return se guarda antes', () => { let v = 1; try { return v; } finally { v = 2; } });
run('pero el objeto es el mismo', () => {
  const o = { v: 1 };
  try { return Object.assign(o, { toString() { return this.v; } }); } finally { o.v = 2; say(o.v); }
});
run('switch dentro de try dentro de bucle', () => {
  for (let i = 0; i < 4; i++) {
    try {
      switch (i) { case 0: continue; case 1: say('uno'); break; case 2: return say('dos'); }
      say('tras switch');
    } finally { say('f' + i); }
  }
});
run('for-of cierra después del finally', () => {
  const it = {
    [Symbol.iterator]() { return this; },
    next: () => ({ value: 1 }),
    return() { say('return()'); return {}; },
  };
  for (const x of it) { try { return say('cuerpo'); } finally { say('finally'); } }
});
run('for-of dentro de finally', () => {
  try { throw 'x'; } catch { say('c'); } finally { for (const x of [1, 2, 3]) { if (x === 2) continue; say(x); } }
  return 'fin';
});
run('finally que llama a otra función con finally', () => {
  const g = () => { try { return 'g'; } finally { say('fg'); } };
  try { throw 'x'; } catch { return 'c'; } finally { say(g()); }
});
run('anidados con saltos distintos', () => {
  let r = '';
  x: for (let i = 0; ; i++) {
    try {
      try { if (i === 0) continue; if (i === 1) throw 'e'; if (i === 2) break x; } finally { r += 'a' + i; }
    } catch (e) { r += e; } finally { r += 'b' + i; }
  }
  return r;
});
run('generador', () => {
  function* g() {
    for (let i = 0; i < 3; i++) {
      try {
        const got = yield i;
        if (got === 'sal') return 'salió';
        if (got) continue;
      } finally { say('f' + i); yield 'desde finally ' + i; }
    }
  }
  const it = g();
  const r = [];
  for (const v of [undefined, 1, undefined, 'sal', undefined, undefined]) r.push(it.next(v).value);
  return r;
});
run('try sin nada', () => { try {} finally {} try {} catch {} return 'nada'; });
run('muchos seguidos', () => {
  let n = 0;
  for (let i = 0; i < 1000; i++) {
    try { if (i % 3 === 0) continue; if (i % 7 === 0) throw i; n++; } catch (e) { n += 1000; } finally { n += 0.5; }
  }
  return n;
});
run('variables de bloque capturadas', () => {
  const fs = [];
  for (let i = 0; i < 3; i++) {
    try { let j = i * 2; fs.push(() => [i, j]); if (i === 1) continue; j++; } finally { let k = i; fs.push(() => k); }
  }
  return JSON.stringify(fs.map(f => f()));
});
run('catch sin variable y con el mismo nombre fuera', () => {
  const e = 'fuera';
  try { throw 'dentro'; } catch { return e; }
});
run('return en catch de un throw en finally', () => {
  try { try { throw 1; } finally { throw 2; } } catch (e) { return e; }
});
run('goto fingido', () => {
  let state = 0;
  for (;;) switch (state) { case 0: state = 2; continue; case 1: return say('uno'); case 2: say('dos'); state = 1; }
});
