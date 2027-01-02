// Cambia al azar una familia de clases y mira después de cada cambio que los sitios que ya se han usado mucho digan lo mismo que buscar la propiedad a mano.
const { seed, turns } = globalThis.settings;
let state = seed >>> 0 || 1;
const random = (n) => { state ^= state << 13; state >>>= 0; state ^= state >>> 17; state ^= state << 5; state >>>= 0; return state % n; };
const pick = (list) => list[random(list.length)];
const KEYS = ['f', 'g', 'h', 'k'];
// Un sitio por propiedad, con las formas que toque en cada vuelta.
const reads = { f: (o) => o.f, g: (o) => o.g, h: (o) => o.h, k: (o) => o.k };
const calls = { f: (o) => o.f?.(), g: (o) => o.g?.(), h: (o) => o.h?.(), k: (o) => o.k?.() };
const writes = { f: (o, v) => { o.f = v; }, g: (o, v) => { o.g = v; }, h: (o, v) => { o.h = v; }, k: (o, v) => { o.k = v; } };
const has = { f: (o) => 'f' in o, g: (o) => 'g' in o, h: (o) => 'h' in o, k: (o) => 'k' in o };

let count = 0;
const value = () => { const n = ++count; return random(3) ? () => n : n; };
const describe = (o, key) => {
  for (; o; o = Object.getPrototypeOf(o)) {
    const found = Object.getOwnPropertyDescriptor(o, key);
    if (found) return found;
  }
};
const look = (o, key) => { const d = describe(o, key); return d && ('value' in d ? d.value : d.get?.call(o)); };

let classes = [class { }], objects = [];
const extend = (parent) => class extends parent { };
const grow = () => { const C = extend(pick(classes)); classes.push(C); objects.push(new C(), new C()); };
const inherits = (o, from) => { for (; o; o = Object.getPrototypeOf(o)) if (o === from) return true; return false; };
for (let i = 0; i < 6; i++) grow();

const target = () => { const n = random(10); return n < 6 ? pick(classes).prototype : n < 8 ? pick(classes) : pick(objects); };
const changes = [
  () => { const o = target(); try { o[pick(KEYS)] = value(); } catch { } },
  () => { const v = value(); Reflect.defineProperty(target(), pick(KEYS), { value: v, writable: random(4) > 0, enumerable: true, configurable: true }); },
  () => { const v = value(); Reflect.defineProperty(target(), pick(KEYS), { get: () => v, set: random(2) ? () => { } : undefined, configurable: true }); },
  () => { Reflect.deleteProperty(target(), pick(KEYS)); },
  () => { Reflect.deleteProperty(target(), pick(KEYS)); },
  () => { const from = pick(classes).prototype, to = pick(classes).prototype; if (!inherits(to, from)) Reflect.setPrototypeOf(from, to); },
  () => { const from = pick(classes), to = pick(classes); if (!inherits(to, from)) Reflect.setPrototypeOf(from, to); },
  () => { Reflect.setPrototypeOf(pick(objects), random(8) ? pick(classes).prototype : null); },
  () => { const old = pick(objects); Reflect.setPrototypeOf(pick(objects), { __proto__: pick(classes).prototype, [pick(KEYS)]: value(), old: typeof old }); },
  grow,
  () => { if (classes.length > 12) classes.splice(1, 6); if (objects.length > 24) objects.splice(0, 12); },
  () => { class Stranger { a() { } b() { } } new Stranger().a(); },
  () => { if (!random(6)) Object.freeze(pick(classes).prototype); },
  () => { if (!random(4)) gc(); },
];

for (let turn = 0; turn < turns; turn++) {
  const change = random(changes.length);
  changes[change]();
  for (let i = 0; i < 6; i++) {
    const o = random(4) ? pick(objects) : random(2) ? pick(classes) : pick(classes).prototype, key = pick(KEYS);
    const wrong = (what, got, want) => { throw new Error(`vuelta ${turn}, después del cambio ${change}: ${what} ${key} da ${String(got)} y es ${String(want)}`); };
    for (let n = random(8); n >= 0; n--) {
      const want = look(o, key), got = reads[key](o);
      if (got !== want) wrong('leer', got, want);
      if (has[key](o) !== !!describe(o, key)) wrong('buscar', has[key](o), !!describe(o, key));
      if (want === undefined || typeof want === 'function') {
        const answer = calls[key](o);
        if (answer !== want?.()) wrong('llamar a', answer, want?.());
      }
    }
    if (random(3) === 0) {
      // Uno recién creado: añadirle algo depende de lo que digan sus prototipos.
      const C = pick(classes), fresh = new C(), found = describe(fresh, key), v = value();
      const adds = !found || found.writable === true;
      try { writes[key](fresh, v); } catch { if (adds) wrong('escribir', 'un error', v); }
      if (Object.hasOwn(fresh, key) !== adds) wrong('añadir', Object.hasOwn(fresh, key), adds);
      if (adds && reads[key](fresh) !== v) wrong('leer lo escrito en', reads[key](fresh), v);
    }
  }
}
`${turns} vueltas`;
