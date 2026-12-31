// `finally` se ejecuta siempre y puede cambiar cómo se sale.
const log = [];
const run = (name, f) => {
  let r;
  try { r = 'da ' + f(); } catch (e) { r = 'lanza ' + (e?.message ?? e); }
  console.log(name + ':', r, log.splice(0).join());
};
run('retorno', () => { try { return log.push('try'); } finally { log.push('fin'); } });
run('retorno pisado', () => { try { return 1; } finally { return 2; } });
run('valor ya calculado', () => { let x = 1; try { return x; } finally { x = 2; } });
run('objeto mutado', () => {
  const o = { v: 1 };
  try { return JSON.stringify(o) + (o.v = 5) + o.v; } finally { o.v = 2; }
});
run('error tapado', () => { try { throw new Error('a'); } finally { return 'tapado'; } });
run('error cambiado', () => { try { throw new Error('a'); } finally { throw new Error('b'); } });
run('catch y finally', () => {
  try { throw new Error('a'); } catch (e) { log.push(e.message); return 'c'; } finally { log.push('fin'); }
});
run('error en catch', () => { try { throw 1; } catch { throw new Error('en catch'); } finally { log.push('fin'); } });
run('break', () => {
  for (let i = 0; i < 3; i++) { try { log.push(i); if (i === 1) break; } finally { log.push('f' + i); } }
  return 'x';
});
run('continue', () => {
  for (let i = 0; i < 3; i++) { try { if (i === 1) continue; log.push(i); } finally { log.push('f' + i); } }
  return 'x';
});
run('break en finally', () => { for (; ;) { try { return 'no'; } finally { break; } } return 'sí'; });
run('continue en finally', () => {
  for (let i = 0; i < 3; i++) { try { throw i; } finally { log.push(i); continue; } }
  return 'fin';
});
run('anidados', () => {
  try { try { throw new Error('1'); } finally { log.push('a'); } } catch (e) {
    log.push(e.message);
    try { return 'r'; } finally { log.push('b'); }
  } finally { log.push('c'); }
});
run('tres niveles', () => {
  try { try { try { return 'v'; } finally { log.push(1); } } finally { log.push(2); } } finally { log.push(3); }
});
run('etiqueta', () => {
  fuera: for (let i = 0; i < 2; i++) {
    for (let j = 0; j < 2; j++) { try { if (j) continue fuera; if (i) break fuera; } finally { log.push(`${i}${j}`); } }
  }
  return 'x';
});
run('etiqueta en finally', () => { l: { try { throw 1; } finally { break l; } } return 'sigue'; });
run('retorno en bucle', () => {
  for (const x of [1, 2, 3]) { try { if (x === 2) return x; } finally { log.push('f' + x); } }
});
run('finally sin catch', () => { try { log.push('t'); } finally { log.push('f'); } return 'después'; });
run('error y retorno', () => {
  let r = 'nada';
  try { r = 'try'; null.x; } catch (e) { r += ' catch'; return r; } finally { r += ' finally'; log.push(r); }
});
run('sin parámetro', () => { try { undefined.foo; } catch { return 'capturado'; } });
run('lanzar cosas', () => {
  for (const x of [1, 'a', null, undefined, { a: 1 }, [2]]) try { throw x; } catch (e) { log.push(e === x); }
  return 'x';
});
run('función interior', () => {
  try { return (() => { try { return 'dentro'; } finally { log.push('i'); } })(); } finally { log.push('o'); }
});
run('switch', () => {
  switch (1) { case 1: try { break; } finally { log.push('f'); } case 2: log.push('no'); }
  return 'x';
});
run('generador', () => [...(function* () { try { yield 1; yield 2; } finally { yield 3; log.push('g'); } })()].join());
run('orden', () => { const f = n => (log.push(n), n); try { return f('a') + f('b'); } finally { f('c'); } });
