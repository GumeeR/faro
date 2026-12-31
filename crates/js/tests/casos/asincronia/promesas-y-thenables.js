// Objetos con `then`: cuándo se lee, cuándo se llama y cuántas veces hacen caso las promesas.
const log = [];
const note = (...args) => log.push(args.map(String).join(' '));
const thenable = (name, act) => ({
  get then() {
    note('lee then de', name);
    return (resolve, reject) => { note('llama a then de', name); act(resolve, reject); };
  },
});
Promise.resolve(thenable('A', resolve => resolve('a'))).then(v => note('A →', v));
new Promise(resolve => {
  note('ejecutor');
  resolve(thenable('B', (resolve, reject) => {
    resolve('b');
    reject('no');
    resolve('tampoco');
    throw new Error('ni esto');
  }));
  note('fin del ejecutor');
}).then(v => note('B →', v));
Promise.resolve(thenable('C', () => { throw new Error('desde then'); })).catch(e => note('C ✗', e));
Promise.resolve(
  thenable('D', resolve => resolve(thenable('E', resolve => resolve('anidado')))),
).then(v => note('D →', v));
Promise.resolve({ get then() { throw new RangeError('desde el getter'); } }).catch(e => note('F ✗', e));
Promise.resolve({ then: 5 }).then(v => note('G →', typeof v));
Promise.resolve().then(() => thenable('H', (resolve, reject) => reject('rechazo'))).catch(e => note('H ✗', e));
(async () => {
  note('await →', await thenable('I', resolve => resolve('i')));
  try { await thenable('J', (_, reject) => reject('j')); } catch (e) { note('await ✗', e); }
  note('return →', await (async () => thenable('K', resolve => resolve('k')))());
})();
const self = new Promise(resolve => setImmediate(() => resolve(self)));
self.catch(e => note('ella misma', e));
queueMicrotask(() => note('microtarea'));

// Una promesa con `then` cambiado, y clases derivadas.
const patched = Promise.resolve(1);
patched.then = function (...args) { note('then propio'); return Promise.prototype.then.apply(this, args); };
Promise.resolve(patched).then(v => note('mismo objeto', v, Promise.resolve(patched) === patched));
(async () => note('await no lo usa', await patched))();
Promise.all([patched, 2]).then(v => note('all sí', v));
class Loud extends Promise {
  constructor(executor) { super(executor); note('nueva Loud'); }
  then(...args) { note('Loud.then'); return super.then(...args); }
  static get [Symbol.species]() { note('species'); return Promise; }
}
const loud = Loud.resolve('x');
note(
  loud instanceof Loud,
  loud.then(() => {}) instanceof Loud,
  loud.finally(() => {}) instanceof Loud,
  Loud.resolve(loud) === loud,
  Promise.resolve(loud) === loud,
);
Loud.all([1, loud]).then(v => note('Loud.all', v));
for (const bad of [undefined, 5, {}]) try { new Promise(bad); } catch (e) { note(e); }
try { Promise(() => {}); } catch (e) { note(e); }
try { Promise.resolve.call(undefined, 1); } catch (e) { note(e); }
try { Promise.prototype.then.call({}, 1); } catch (e) { note(e); }
note(Promise.resolve.call(function (executor) {
  executor(v => note('capacidad', v), () => {});
  this.propio = true;
}, 'z').propio);
try {
  Promise.resolve.call(function (executor) { executor(() => {}, () => {}); executor(() => {}, () => {}); }, 1);
} catch (e) { note(e); }
try { Promise.resolve.call(function () {}, 1); } catch (e) { note(e); }
setImmediate(() => setImmediate(() => console.log(log.join('\n'))));
