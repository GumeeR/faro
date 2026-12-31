// El orden de las microtareas entre promesas, `await` y `queueMicrotask`.
const log = []; const p = s => () => log.push(s);
console.log = (print => (...a) => print(...a))(console.log);
Promise.resolve().then(p('a1')).then(p('a2')).then(p('a3')).then(p('a4'));
Promise.resolve().then(() => { log.push('b1'); return Promise.resolve(); }).then(p('b2'));
Promise.resolve().then(() => { log.push('c1'); return { then(r) { log.push('c-then'); r(); } }; }).then(p('c2'));
queueMicrotask(p('q1'));
(async () => {
  log.push('d0');
  await null;
  log.push('d1');
  await Promise.resolve();
  log.push('d2');
  await { then(r) { log.push('d-then'); r(); } };
  log.push('d3');
})().then(p('d4'));
(async () => {
  try { await Promise.reject(new Error('x')); } catch { log.push('e1'); } finally { log.push('e2'); }
  return Promise.resolve();
})().then(p('e3'));
new Promise(r => { log.push('f0'); r(Promise.resolve()); }).then(p('f1'));
new Promise(r => { r({ then(ok) { log.push('g-then'); ok(); } }); log.push('g0'); }).then(p('g1'));
Promise.all([1, Promise.resolve(2)]).then(p('h'));
Promise.race([Promise.resolve()]).then(p('i'));
Promise.allSettled([]).then(p('j'));
Promise.any([1]).then(p('k'));
Promise.reject().catch(p('l1')).finally(p('l2')).then(p('l3'));
(async function* () { yield 1; yield Promise.resolve(2); return 3; })().next().then(p('m'));
(async () => { for await (const x of [Promise.resolve(1), 2]) log.push('n' + x); log.push('n-fin'); })();
log.push('síncrono');
const wait = n => n ? Promise.resolve().then(() => wait(n - 1)) : undefined;
wait(20).then(() => console.log(log.join(' ')));
