// FinalizationRegistry: qué recibe la función, cuántas veces y qué pasa al dar de baja.
const wait = n => new Promise(done => { const step = () => (n-- > 0 ? setImmediate(step) : done()); step(); });
const log = []; const registry = new FinalizationRegistry(held => log.push(held)); const token = {}, other = {};
(() => {
  const twice = {}; registry.register(twice, 'dos veces, 1'); registry.register(twice, 'dos veces, 2');
  registry.register({}, 'dado de baja', token);
  registry.register({}, 'dado de baja también', token);
  registry.register({}, 'de otra ficha', other);
  registry.register({}, undefined);
  registry.register({}, 5);
  registry.register(Symbol('un símbolo'), 'símbolo');
  const self = {};
  registry.register(self, 'ficha de sí mismo', self);
  const kept = new Map();
  registry.register(kept, 'mapa');
})();
const alive = {}; registry.register(alive, 'vivo');
const throwing = new FinalizationRegistry(held => { log.push('antes de lanzar ' + held); });
(() => { throwing.register({}, 'a'); throwing.register({}, 'b'); })();
console.log(registry.unregister(token), registry.unregister(token), registry.unregister({}));
(async () => {
  await wait(3); gc(); await wait(5); gc(); await wait(5);
  console.log(log.map(String).sort().join('; ')); console.log(alive !== undefined);
  // El objeto que se recupera durante el mismo turno sigue vivo hasta que acaba.
  const ref = (() => new WeakRef({ v: 1 }))();
  gc();
  console.log(ref.deref()?.v, ref.deref() === ref.deref());
  await wait(3);
  gc();
  await wait(1);
  console.log(ref.deref());
  const weakSet = new WeakSet();
  let o = {};
  weakSet.add(o);
  const r2 = new WeakRef(o);
  o = null;
  await wait(2);
  gc();
  await wait(1);
  console.log(r2.deref());
})();
