// De qué rechazos se queja el anfitrión: de los que nadie ha atendido cuando se acaban las microtareas.
Promise.reject(new Error('uno'));
Promise.reject('dos');
const handled = Promise.reject('no se ve');
handled.catch(() => { });
const late = Promise.reject('atendido a tiempo'); queueMicrotask(() => late.catch(e => console.log('visto', e)));
(async () => { throw new TypeError('en una función asíncrona'); })();
Promise.reject('tres').then(() => { });
Promise.reject('cuatro').finally(() => { });
new Promise((_, no) => no('cinco'));
Promise.all([Promise.reject('seis'), Promise.reject('siete')]);
(async () => { await Promise.reject('ocho'); })();
(async () => { const p = Promise.reject('nueve'); await null; await p; })().catch(e => console.log('recogido', e));
Promise.resolve().then(() => { throw 'diez'; });
queueMicrotask(() => { throw new RangeError('en una microtarea'); });
console.log('fin del guion');
