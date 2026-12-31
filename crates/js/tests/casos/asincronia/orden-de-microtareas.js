// En qué orden se ejecutan las reacciones de las promesas y las continuaciones de `await`.
const log = m => console.log(m);
log('1 síncrono');
queueMicrotask(() => log('micro 1'));
Promise.resolve().then(() => log('then 1')).then(() => log('then 2')).then(() => log('then 3'));
(async () => { log('2 async'); await null; log('await 1'); await null; log('await 2'); })();
new Promise(r => { log('3 ejecutor'); r(); log('4 tras resolver'); }).then(() => log('promesa'));
Promise.reject(1).catch(() => log('catch')).finally(() => log('finally')).then(() => log('tras finally'));
(async () => {
  try { await Promise.reject('e'); } catch (e) { log('capturado ' + e); } finally { log('fin async'); }
})();
Promise.resolve(Promise.resolve('p')).then(log);
new Promise(r => r(Promise.resolve('anidada'))).then(log);
Promise.resolve({ then(f) { log('then propio'); f('thenable'); } }).then(log);
(async () => Promise.resolve('devuelta'))().then(log);
(async () => 'valor')().then(log);
(async () => { return await 'con await'; })().then(log);
(async () => { for await (const x of [1, Promise.resolve(2)]) log('for await ' + x); })();
queueMicrotask(() => { log('micro 2'); queueMicrotask(() => log('micro 3')); });
Promise.all([1, Promise.resolve(2)]).then(v => log('all ' + v));
Promise.race([Promise.resolve('r1'), 'r2']).then(v => log('race ' + v));
Promise.allSettled([Promise.reject(1)]).then(v => log('settled ' + v[0].status));
Promise.any([Promise.reject(1), 'any']).then(log);
log('5 último síncrono');
