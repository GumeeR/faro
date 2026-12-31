// Todas las formas de salir de un `try` combinadas con todas las de salir de su `finally`.
const exits = { nada: '', return: 'return "R"', throw: 'throw "T"', break: 'break l', continue: 'continue l' };
for (const [a, first] of Object.entries(exits)) for (const [b, last] of Object.entries(exits)) {
  const f = new Function(
    'log',
    `let n = 0; l: while (n++ < 2) { try { log.push('t' + n); ${first.replace('"', '"1')} } finally { log.push('f' + n); ${last.replace('"', '"2')} } log.push('d' + n); } return 'fin';`,
  ), log = [];
  let result;
  try { result = 'da ' + f(log); } catch (e) { result = 'lanza ' + e; }
  console.log(a, '/', b, '→', result, log.join());
}
for (const [a, first] of Object.entries(exits)) for (const [b, middle] of Object.entries(exits)) {
  const f = new Function(
    'log',
    `l: for (const n of [1, 2]) { try { log.push('t' + n); if (n === 1) throw 'E'; ${first} } catch (e) { log.push('c' + n + e); ${middle} } finally { log.push('f' + n); } log.push('d' + n); } return 'fin';`,
  ), log = [];
  let result;
  try { result = 'da ' + f(log); } catch (e) { result = 'lanza ' + e; }
  console.log(a, '/', b, '→', result, log.join());
}
const t = (name, f) => { try { console.log(name, f()); } catch (e) { console.log(name, '!', String(e)); } };
t('el valor se guarda antes', () => {
  let x = 1;
  const f = () => { try { return x; } finally { x = 2; } };
  return [f(), x].join();
});
t('el objeto es el mismo', () => {
  const f = () => { const o = { a: 1 }; try { return o; } finally { o.a = 2; } };
  return f().a;
});
t('finally que lanza tapa', () => { try { throw 'a'; } finally { throw 'b'; } });
t('catch que lanza', () => {
  try { try { throw 'a'; } catch (e) { throw e + 'b'; } finally { } } catch (e) { return e; }
});
t('sin parámetro', () => { try { throw 1; } catch { return 'ok'; } });
t('anidados', () => {
  const log = [];
  try {
    try { try { throw 1; } finally { log.push('a'); } } finally { log.push('b'); }
  } catch (e) { log.push(e); } finally { log.push('c'); }
  return log.join();
});
t('en generador', () => {
  const log = [];
  function* g() { try { yield 1; yield 2; } finally { log.push('limpia'); yield 'extra'; log.push('sale'); } }
  const it = g();
  it.next();
  log.push(JSON.stringify(it.return('R')));
  log.push(JSON.stringify(it.next()));
  log.push(JSON.stringify(it.next()));
  return log.join(' ');
});
t('return en catch y finally', () => (() => { try { throw 1; } catch { return 'c'; } finally { return 'f'; } })());
t('bucle dentro de finally', () => {
  const log = [];
  (() => { try { return; } finally { for (const i of [1, 2, 3]) { if (i === 2) continue; log.push(i); } } })();
  return log.join();
});
t('closure', () => {
  const fs = [];
  for (let i = 0; i < 3; i++) try { throw i; } catch (e) { fs.push(() => e); } finally { fs.push(() => 'f' + i); }
  return fs.map(f => f()).join();
});
t('valor de un programa', () => [
  eval('1; try { 2 } finally { 3 }'),
  eval('try { throw 1 } catch { 4 } finally { 5 }'),
  eval('do { try { 6; break } finally { 7 } } while (0)'),
  eval('do { 8; try { 9 } finally { 10; break } } while (0)'),
].join());
(async () => {
  const log = [];
  const f = async () => { try { return await Promise.resolve('r'); } finally { await null; log.push('fin'); } };
  log.push(await f());
  const g = async () => { try { await Promise.reject('x'); } catch (e) { return e; } finally { log.push('g'); } };
  log.push(await g());
  console.log('asíncrona', log.join());
})();
