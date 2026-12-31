// Basura con la forma de casi todo lo que se puede enlazar: tras recoger, los WeakRef están vacíos y lo que se usa sigue.
const refs = {}, kept = {};
const track = (name, make) => { const [garbage, live] = make(); refs[name] = new WeakRef(garbage); kept[name] = live; };
track('cierre que se guarda a sí mismo', () => { const o = {}; o.f = () => o; return [o, null]; });
track('generador parado', () => { const o = {}; o.g = (function* () { yield o; })(); o.g.next(); return [o, null]; });
track('generador sin empezar', () => { const o = {}; o.g = (function* (x) { yield x; })(o); return [o, null]; });
track('función asíncrona parada', () => {
  const o = {};
  o.p = (async () => { await new Promise(resolve => { o.never = resolve; }); return o; })();
  return [o, null];
});
track('promesa con reacciones', () => {
  const o = {};
  o.p = new Promise(() => {});
  o.p.then(() => o).finally(() => o);
  return [o, null];
});
track('clase con privados', () => {
  class C { #me = this; static last = null; get me() { return this.#me; } }
  const c = new C();
  C.last = c;
  return [c, null];
});
track('mapa que se contiene', () => { const m = new Map(); m.set(m, { m }).set('x', [m]); return [m, null]; });
track('conjunto en su propio elemento', () => { const s = new Set(); s.add({ s }); return [s, null]; });
track('WeakMap con ciclo por el valor', () => {
  const w = new WeakMap(), k = {};
  w.set(k, { k, w });
  k.w = w;
  return [k, null];
});
track('proxy', () => { const t = {}, h = {}; const p = new Proxy(t, h); t.p = p; h.p = p; return [p, null]; });
track('bound', () => { const o = {}; o.b = function () {}.bind(o, o); return [o, null]; });
track('arguments', () => { const o = {}; (function (a) { o.args = arguments; o.f = () => a; })(o); return [o, null]; });
track('getter en defineProperty', () => {
  const o = {};
  Object.defineProperty(o, 'x', { get: () => o });
  return [o, null];
});
track('iterador de un array', () => { const a = [], it = a.values(); a.push(it); return [a, null]; });
track('ayudante de iterador', () => { const o = {}; o.it = [o].values().map(() => o); return [o, null]; });
track('error con causa', () => { const e = new Error('x'); e.cause = { e }; return [e, null]; });
track('prototipos cruzados', () => { function F() {} F.prototype.self = new F(); return [F.prototype, null]; });
track('símbolo como clave', () => { const s = Symbol(), o = { [s]: null }; o[s] = o; return [o, null]; });
track('lista muy larga', () => {
  let head = null;
  for (let i = 0; i < 20000; i++) head = { next: head };
  let last = head;
  while (last.next) last = last.next;
  last.next = head;
  return [head, null];
});
track('usado por un cierre vivo', () => { const o = { v: 1 }; return [o, () => o.v]; });
track('usado por un mapa vivo', () => { const o = {}; return [o, new Map([[o, 1]])]; });
track('usado por una promesa viva', () => { const o = {}; return [o, Promise.resolve(o)]; });
track('usado por un generador vivo', () => {
  const o = {};
  const g = (function* () { yield 1; return o; })();
  g.next();
  return [o, g];
});
track('usado por un campo privado vivo', () => {
  const o = {};
  class K { #o = o; get() { return this.#o; } }
  return [o, new K()];
});
track('usado por la clave de un WeakMap viva', () => {
  const o = {}, k = {}, w = new WeakMap([[k, o]]);
  return [o, { k, w }];
});
track('no por un WeakMap sin su clave', () => { const o = {}, w = new WeakMap([[o, 1]]); return [o, w]; });
track('usado por un proxy vivo', () => { const o = {}; return [o, new Proxy(o, {})]; });
track('usado por una función ligada', () => { const o = {}; return [o, (function () { return this; }).bind(o)]; });
track('usado por el prototipo de otro', () => { const o = {}; return [o, Object.create(o)]; });
setImmediate(() => {
  gc();
  setImmediate(() => {
    gc();
    for (const [name, ref] of Object.entries(refs)) console.log(name + ':', ref.deref() ? 'vivo' : 'recogido');
    console.log(kept['usado por un cierre vivo'](), kept['usado por un generador vivo'].next().done);
  });
});
