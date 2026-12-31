// `new Promise`, `then`, `catch` y `finally`, con todo lo que se les puede pasar mal.
const t = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', `${e.name}: ${e.message}`); }
};
const show = name => [
  v => console.log(name, 'cumplida', v),
  e => console.log(name, 'rechazada', e instanceof Error ? `${e.name}: ${e.message}` : e),
];
t('sin new', () => Promise(() => { })); t('sin función', () => new Promise()); t('con un número', () => new Promise(5));
new Promise((ok, no) => { ok(1); ok(2); no(3); throw 4; }).then(...show('solo la primera'));
new Promise(() => { throw new TypeError('al construir'); }).then(...show('lanza'));
const self = new Promise(r => setImmediate_(() => r(self)));
function setImmediate_(f) { Promise.resolve().then(f); }
self.then(...show('a sí misma'));
new Promise(r => r({ get then() { throw new RangeError('al leer then'); } })).then(...show('then que lanza al leerse'));
new Promise(r => r({ then() { throw new RangeError('en then'); } })).then(...show('then que lanza'));
new Promise(r => r({ then(ok) { ok(1); throw 2; } })).then(...show('then que lanza tarde'));
new Promise(r => r({ then: 5 })).then(v => console.log('then que no es función', v));
new Promise(r => r(Object.assign(() => { }, { then(ok) { ok('función con then'); } }))).then(...show('función'));
Promise.resolve(1).then(5, null).then(undefined).then(...show('argumentos que no son funciones'));
Promise.reject(1).then(v => v).then(...show('rechazo que atraviesa'));
Promise.resolve(1).finally(() => 2).then(...show('finally no cambia'));
Promise.resolve(1).finally(() => { throw 3; }).then(...show('finally que lanza'));
Promise.reject(1).finally(() => 2).then(...show('finally tras rechazo'));
Promise.resolve(1).finally(() => Promise.reject(4)).then(...show('finally que rechaza'));
Promise.resolve(5).finally().then(...show('finally sin nada'));
Promise.resolve(6).finally(7).then(...show('finally con número'));
t('then sin promesa', () => Promise.prototype.then.call({}, 1));
t('catch genérico', () => Promise.prototype.catch.call({ then: (a, b) => [typeof a, b].join() }, 'x'));
t('finally genérico', () => Promise.prototype.finally.call({ then: (a, b) => typeof a + typeof b }, () => { }));
t('finally sin objeto', () => Promise.prototype.finally.call(1));
const p1 = Promise.resolve(1);
console.log(Promise.resolve(p1) === p1, Promise.resolve(1) === p1, Object.prototype.toString.call(p1));
class Mine extends Promise { }
console.log(
  Mine.resolve(p1) === p1,
  Mine.resolve(1) instanceof Mine,
  Mine.resolve(1).then(() => { }) instanceof Mine,
  Promise.resolve(Mine.resolve(1)) instanceof Mine,
  Mine.reject(1).catch(() => { }).constructor.name,
);
t('species', () => {
  class S extends Promise { static get [Symbol.species]() { return Promise; } }
  return S.resolve(1).then(() => { }).constructor.name;
});
t('resolve sin this', () => Promise.resolve.call(undefined, 1));
t('resolve con otro constructor', () => {
  const r = Promise.resolve.call(function (ex) { ex(v => { this.v = v; }, () => { }); }, 7);
  return r.v;
});
t('constructor que no llama', () => Promise.resolve.call(function (ex) { }, 7));
t('constructor que llama dos veces', () => Promise.resolve.call(function (ex) {
  ex(() => { }, () => { });
  ex(() => { }, () => { });
}, 7));
let resolve;
const order = [];
const later = new Promise(r => { resolve = r; });
later.then(() => order.push(1));
later.then(() => order.push(2));
resolve();
later.then(() => order.push(3)).then(() => console.log(order.join()));
console.log(resolve.length, JSON.stringify(resolve.name), resolve());
const w = Promise.withResolvers();
console.log(Object.keys(w).join(), w.promise);
w.resolve('desde fuera');
w.promise.then(...show('withResolvers'));
Promise.try((a, b) => a + b, 1, 2).then(...show('try'));
Promise.try(() => { throw 5; }).then(...show('try que lanza'));
t('try sin función', () => { Promise.try(1).catch(e => console.log('try rechaza', e.message)); return 'no lanza'; });
console.log(Promise.resolve(1), Promise.reject(2).catch(() => { }) && 0, new Promise(() => { }), [
  Promise.resolve({ a: 1 }),
]);
const rej = Promise.reject(new Error('visto'));
rej.catch(() => { });
console.log(String(rej), Promise.length, Promise.prototype.then.length);
