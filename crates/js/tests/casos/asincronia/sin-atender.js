// Promesas rechazadas sin nadie que las atienda y errores dentro de microtareas.
Promise.reject(new Error('nadie'));
const attended = Promise.reject('atendida después');
Promise.resolve().then(() => attended.catch(e => console.log('atendida:', e)));
(async () => { throw new TypeError('async sin catch'); })();
queueMicrotask(() => { throw new Error('en microtarea'); });
queueMicrotask(() => console.log('la siguiente se ejecuta igual'));
Promise.resolve().then(() => { throw 'desde then'; });
new Promise((_, r) => r()).finally(() => { });
Promise.all([Promise.reject('all')]);
Promise.reject('con catch').catch(() => { });
const chain = Promise.reject('cadena');
chain.then(() => { }).then(() => { });
const p = Promise.reject('dos ramas');
p.then(() => { });
p.catch(() => { });
console.log('fin síncrono');
