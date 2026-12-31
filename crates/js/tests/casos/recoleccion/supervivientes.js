// Lo que todavía se puede alcanzar no se puede soltar, por enrevesado que sea el camino.
const wait = n => new Promise(done => { const step = () => (n-- > 0 ? setImmediate(step) : done()); step(); });
const collected = [], registry = new FinalizationRegistry(name => collected.push(name));
const track = (name, o) => { registry.register(o, name); return o; };
const roots = {};
roots.closure = (() => { const o = track('en un cierre', { v: 1 }); return () => o.v; })();
roots.chain = (() => {
  let head = track('al final de una lista', { v: 2 });
  for (let i = 0; i < 3000; i++) head = { next: head };
  return head;
})();
roots.generator = (() => {
  function* g(o) { yield 0; yield o.v; }
  const it = g(track('en un generador', { v: 3 }));
  it.next();
  return it;
})();
let release; const gate = new Promise(r => { release = r; });
roots.waiting = (async () => { const o = track('en una función asíncrona', { v: 4 }); await gate; return o.v; })();
roots.pending = (() => { const o = track('en un then', { v: 5 }); return gate.then(() => o.v); })();
const key = {}, weak = new WeakMap(); weak.set(key, track('valor de una clave viva', { v: 6, key }));
const inner = new WeakMap();
(() => {
  const k2 = {};
  key.k2 = k2;
  inner.set(k2, track('clave dentro de una clave', { v: 7 }));
  weak.set(k2, inner);
})();
roots.map = new Map([[track('clave de un mapa', { v: 8 }), 1]]);
roots.bound = (function () { return this.v; }).bind(track('this ligado', { v: 9 }));
roots.getter = (() => { const o = track('en un acceso', { v: 10 }); return { get x() { return o.v; } }; })();
roots.proxy = new Proxy(track('destino de un proxy', { v: 11 }), {});
roots.symbolic = { [Symbol.for('clave')]: track('en un símbolo', { v: 12 }) };
roots.array = [, , track('en un array con huecos', { v: 13 })];
roots.promise = Promise.resolve(track('valor de una promesa', { v: 14 }));
class Holder {
  #o = track('campo privado', { v: 15 });
  static o = track('campo estático', { v: 16 });
  get v() { return this.#o.v + Holder.o.v; }
}
roots.holder = new Holder();
(() => { track('sin nadie', { v: 0 }); track('sin nadie 2', [[]]); })();
(async () => {
  await wait(3); gc(); gc(); await wait(3);
  console.log(collected.sort().join());
  let node = roots.chain; while (node.next) node = node.next;
  console.log(
    roots.closure(),
    node.v,
    roots.generator.next().value,
    weak.get(key).v,
    weak.get(key).key === key,
    weak.get(key.k2).get(key.k2).v,
    [...roots.map.keys()][0].v,
    roots.bound(),
    roots.getter.x,
    roots.proxy.v,
    roots.symbolic[Symbol.for('clave')].v,
    roots.array[2].v,
    (await roots.promise).v,
    roots.holder.v,
  );
  release(); console.log(await roots.waiting, await roots.pending);
  for (const name in roots) delete roots[name];
  weak.delete(key); delete key.k2;
  await wait(3); gc(); await wait(3); gc(); await wait(3);
  console.log(collected.filter(name => name !== 'campo estático').sort().join('; '));
})();
