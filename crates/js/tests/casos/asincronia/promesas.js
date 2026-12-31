const p = new Promise((a, b) => { a(1); a(2); b(3); throw new Error('ignorado'); });
p.then(v => console.log('primera', v));
new Promise(() => { throw new Error('ejecutor'); }).catch(e => console.log(e.message));
Promise.reject(new Error('r')).then(() => console.log('no'), e => {
  console.log('segundo', e.message);
  return 'recuperado';
}).then(console.log);
Promise.resolve(1).then(5).then(v => console.log('no función', v));
Promise.reject(2).then(1, 2).catch(v => console.log('pasa', v));
Promise.resolve(1).finally(() => 'ignorado').then(v => console.log('finally', v));
Promise.resolve(1).finally(() => { throw 'de finally'; }).catch(v => console.log(v));
Promise.reject(1).finally(() => Promise.reject(2)).catch(v => console.log('cambia', v));
Promise.resolve(1).finally(() => new Promise(r => r('espera'))).then(v => console.log(v));
const self = new Promise(r => queueMicrotask(() => r(self)));
self.catch(e => console.log(e.name, e.message));
const thrower = { get then() { throw new Error('then getter'); } };
Promise.resolve().then(() => thrower).catch(e => console.log(e.message));
Promise.resolve({ then(a, b) { a(1); b(2); throw 3; } }).then(v => console.log('una vez', v));
Promise.resolve({ then: 5 }).then(v => console.log(v));
Promise.resolve({ then(a) { throw 'antes'; } }).catch(v => console.log(v));
Promise.resolve({ then(a) { a({ then(b) { b('dos niveles'); } }); } }).then(console.log);
for (const f of [
  () => Promise(),
  () => new Promise(),
  () => new Promise(5),
  () => Promise.resolve.call(5),
  () => Promise.prototype.then.call({}),
  () => new Promise({}),
  () => Promise.all.call(undefined, []),
]) try { f(); } catch (e) { console.log(e.name, e.message); }
console.log(
  Promise.resolve(p) === p,
  p.constructor === Promise,
  Object.prototype.toString.call(p),
  p,
  Promise.reject(1).catch(() => { }),
  Promise.length,
  Object.getOwnPropertyNames(Promise.prototype),
  Promise[Symbol.species] === Promise,
);
const { promise, resolve, reject } = Promise.withResolvers();
promise.then(v => console.log('withResolvers', v));
resolve('ok');
reject('no');
if (Promise.try) {
  Promise.try((a, b) => a + b, 1, 2).then(v => console.log('try', v));
  Promise.try(() => { throw 'x'; }).catch(v => console.log('try', v));
  Promise.try(async () => 'as').then(console.log);
}
const order = [];
const late = Promise.resolve('tarde');
late.then(v => order.push('a'));
late.then(v => order.push('b'));
Promise.resolve().then(() => 0).then(() => 0).then(() => console.log(order.join()));
let r1;
new Promise(r => { r1 = r; }).then(v => console.log('resuelta fuera', v));
r1('x');
const executor = [];
new Promise((...a) => executor.push(a.length, ...a.map(f => typeof f + f.length + JSON.stringify(f.name))));
console.log(executor);
