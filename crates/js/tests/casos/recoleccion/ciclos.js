// Estructuras que se señalan a sí mismas: contar referencias no basta para soltarlas.
const builders = {
  objeto: () => { const o = {}; o.self = o; return o; },
  dos: () => { const a = {}, b = { a }; a.b = b; return a; },
  array: () => { const a = [1, 2]; a.push([a]); return a; },
  cierre: () => { const f = () => f; return f; },
  'cierre en objeto': () => { const o = { f: () => o }; return o; },
  Map: () => { const m = new Map(); m.set(m, m); return m; },
  'clave de Map': () => { const k = {}; k.map = new Map([[k, 1]]); return k; },
  Set: () => { const s = new Set(); s.add([s]); return s; },
  'valor de WeakMap': () => { const k = {}, m = new WeakMap(); m.set(k, { k, m }); return k; },
  'WeakMap en su clave': () => { const k = {}; k.map = new WeakMap([[k, k]]); return k; },
  'dos WeakMap': () => {
    const a = {}, b = {}, m = new WeakMap(), n = new WeakMap();
    m.set(a, b);
    n.set(b, a);
    a.n = n;
    b.m = m;
    return a;
  },
  Proxy: () => { const t = {}; const p = new Proxy(t, { t }); t.p = p; return p; },
  bind: () => { const o = {}; o.f = (function () { }).bind(o, o); return o.f; },
  acceso: () => { const o = {}; Object.defineProperty(o, 'x', { get: () => o, set(v) { o.y = v; } }); return o; },
  clase: () => { class C { static self = C; m() { return C; } } return C; },
  instancia: () => { class C { #me = this; get me() { return this.#me; } } return new C(); },
  generador: () => { let g; function* f() { const me = g; yield me; yield me; } g = f(); g.next(); return g; },
  'generador sin empezar': () => { const o = {}; o.g = (function* (x) { yield x; })(o); return o; },
  'promesa pendiente': () => { const p = new Promise(() => { }); p.then(() => p); return p; },
  'función asíncrona parada': () => {
    const o = {};
    o.never = new Promise(() => { });
    o.p = (async () => { await o.never; return o; })();
    return o;
  },
  'resolver dentro': () => { const o = {}; o.p = new Promise(r => { o.r = r; }); return o; },
  'promesa cumplida': () => { const o = {}; o.p = Promise.resolve(o); return o; },
  iterador: () => { const a = []; a.push(a[Symbol.iterator]()); return a; },
  'ayudante de iterador': () => { const o = {}; o.it = [1, 2].values().map(() => o); o.it.next(); return o; },
  error: () => { const e = new Error('x'); e.cause = e; return e; },
  arguments: () => { const o = {}; (function (a) { o.args = arguments; })(o); return o; },
  prototipo: () => { const p = {}; p.child = Object.create(p); return p; },
  eval: () => { const o = {}; o.f = eval('() => o'); return o; },
  'símbolo': () => { const o = {}; o[Symbol('s')] = o; return o; },
  envuelto: () => { const s = new String('x'); s.s = s; return s; },
  largo: () => {
    const first = {};
    let last = first;
    for (let i = 0; i < 5000; i++) last = { last };
    first.last = last;
    return first;
  },
  registro: () => {
    const o = {};
    o.registry = new FinalizationRegistry(() => o);
    o.registry.register({}, o);
    return o;
  },
  referencia: () => { const o = {}; o.ref = new WeakRef(o); return o; },
};
const collected = new Set(), registry = new FinalizationRegistry(name => collected.add(name)), refs = {};
for (const [name, build] of Object.entries(builders)) (() => {
  const o = build();
  registry.register(o, name);
  refs[name] = new WeakRef(o);
})();
console.log(Object.values(refs).every(ref => ref.deref() !== undefined));
const wait = n => new Promise(done => { const step = () => (n-- > 0 ? setImmediate(step) : done()); step(); });
(async () => {
  await wait(3); gc(); await wait(3); gc(); await wait(3);
  for (const name in refs) console.log(name, refs[name].deref() === undefined, collected.has(name));
})();
