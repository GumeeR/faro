// Getters y setters desde código ya traducido: cuando cambian, fallan, no acaban o no son funciones corrientes.
const hot = (f, n = 400) => { let last; for (let i = 0; i < n; i++) last = f(i); return last; };
const attempt = (f) => { try { return f(); } catch (e) { return `${e.name}: ${e.message}`; } };
const proto = { get x() { return this.v; }, set x(v) { this.v = v; } };
const o = { __proto__: proto, v: 1 }, read = (o) => o.x, write = (o, v) => (o.x = v);
console.log(hot(() => read(o)), hot((i) => write(o, i)), o.v, read(o));
// El valor de una asignación es lo asignado, devuelva lo que devuelva el setter.
const odd = { set x(v) { this.seen = [v]; return 'otra cosa'; } };
console.log(hot((i) => { const r = odd.x = i; return [r, odd.seen[0]]; }), hot((i) => { let a, b; a = b = odd.x = { i }; return a === b && a.i; }));
// Cada operador lee y escribe una vez, y en orden.
let log = [];
const noisy = { n: 0, get x() { log.push('lee'); return this.n; }, set x(v) { log.push('escribe ' + v); this.n = v; } };
const operators = [(o) => o.x += 2, (o) => o.x++, (o) => ++o.x, (o) => o.x ??= 5, (o) => o.x ||= 7, (o) => o.x &&= 9, (o) => o.x **= 2, (o) => o.x--, (o) => ([o.x] = [3]), (o) => ({ a: o.x } = { a: 4 })];
for (const f of operators) { hot((i) => { noisy.n = i % 3; log = []; return f(noisy); }); noisy.n = 0; log = []; const r = f(noisy); noisy.n = null; f(noisy); console.log(r, log.join()); }
// El getter cambia la forma, borra la propiedad o se sustituye a sí mismo.
const grows = { get x() { this['k' + Object.keys(this).length] = 1; return Object.keys(this).length; } };
console.log(hot(() => read(grows), 300));
const lazy = () => ({ get x() { delete this.x; return this.x = { hecho: true }; } });
console.log(hot(() => { const l = lazy(); return [l.x === l.x, Object.getOwnPropertyDescriptor(l, 'x').writable]; }));
const replaced = { get x() { Object.defineProperty(this, 'x', { value: 'fijo' }); return 'primero'; } };
console.log(hot((i) => (i === 399 ? [read(replaced), read(replaced)] : read(o))));
const self = {}; const swap = (n) => Object.defineProperty(self, 'x', { configurable: true, get() { swap(n + 1); return n; } }); swap(0);
console.log(hot(() => read(self)));
const gone = { __proto__: { get x() { delete Object.getPrototypeOf(this).x; return 'último'; } } };
console.log(read(gone), read(gone), hot(() => read(gone)));
// La página cambia el getter después, o lo convierte en un valor, o quita solo una de las dos mitades.
const late = { get x() { return 'antes'; } }; hot(() => read(late));
Object.defineProperty(late, 'x', { get: () => 'después', configurable: true }); console.log(hot(() => read(late)));
Object.defineProperty(late, 'x', { get: undefined, set() { } }); console.log(hot(() => read(late)), hot(() => write(late, 1)));
Object.defineProperty(late, 'x', { value: 8, writable: true }); console.log(read(late), write(late, 2), read(late));
// Sin setter: en silencio, o con error si es estricto.
const only = { get x() { return 1; } }, strict = (o, v) => { 'use strict'; o.x = v; return o.x; };
console.log(hot(() => write(only, 3)), only.x, attempt(() => hot(() => strict(only, 3))), attempt(() => strict(Object.freeze({ x: 1 }), 2)));
// Lanzan.
const fails = { get x() { throw new TypeError('al leer'); }, set x(v) { throw new RangeError('al escribir ' + v); } };
console.log(hot(() => attempt(() => read(fails))), hot((i) => attempt(() => write(fails, i))));
console.log(hot((i) => { let s = ''; for (let k = 0; k < 3; k++) { try { s += k === 1 ? fails.x : o.v; } catch (e) { s += '!'; } finally { s += '.'; } } return s; }));
// Se llaman a sí mismos sin fin.
const endless = { get x() { return this.x; }, set y(v) { this.y = v; } };
console.log(attempt(() => read(endless)), attempt(() => { endless.y = 1; }), read(o));
const deep = { n: 0, get x() { return this.n-- > 0 ? this.x + 1 : 0; } }; console.log(hot((i) => { deep.n = i % 50; return read(deep); }), (deep.n = 2000, read(deep)));
// Otras clases de función.
const kinds = {
  flecha: () => 1, atada: function () { return [this.v, ...arguments]; }.bind({ v: 'atada' }, 7), generador: function* () { yield this.v; }, asincrona: async function () { return this.v; }, asincronaQueGenera: async function* () { },
  clase: class { }, proxy: new Proxy(function () { return ['proxy', this.v]; }, {}), proxyVacio: new Proxy(() => 3, { apply: (_, self, args) => ['apply', self.v, args.length] }), rust: Object.prototype.toString, otra: Function.prototype.call, aplica: Function.prototype.apply, compleja: function (a = 5, ...b) { return [this.v, a, b.length, arguments.length]; },
};
for (const [name, get] of Object.entries(kinds)) {
  const holder = Object.defineProperty({ v: 'yo' }, 'x', { get, set: get });
  const shown = hot(() => attempt(() => { const r = read(holder); return typeof r?.next === 'function' ? [...(r[Symbol.iterator]?.() ?? [])] : r instanceof Promise ? 'promesa' : r; }));
  console.log(name, shown, attempt(() => hot((i) => write(holder, i))));
}
// `this` primitivo: se envuelve si el getter no es estricto.
for (const P of [String, Number, Boolean, Symbol, BigInt]) {
  Object.defineProperty(P.prototype, 'sloppy', { get() { return [typeof this, this instanceof P]; }, set(v) { log = [typeof this, v]; }, configurable: true });
  Object.defineProperty(P.prototype, 'strict', { get() { 'use strict'; return typeof this; }, set(v) { 'use strict'; log = [typeof this, v]; }, configurable: true });
  const value = P === Symbol ? Symbol('s') : P === BigInt ? 1n : P('7');
  console.log(hot(() => value.sloppy), hot(() => value.strict), hot((i) => { value.sloppy = i; return log; }), hot((i) => { value.strict = i; return log; }));
}
console.log(hot(() => 'a'.sloppy[0] + 'a'.strict), hot(() => 'texto'.length), hot(() => attempt(() => read(null))), hot(() => attempt(() => write(undefined, 1))));
// `super.x`, `Reflect` y `Proxy`: quién es `this`.
class A { get x() { return ['A', this.v]; } set x(v) { this.w = ['A', v]; } static get s() { return this.name; } }
class B extends A { constructor() { super(); this.v = 'b'; } get x() { return ['B', ...super.x]; } set x(v) { super.x = v + 1; } static get s() { return 'B de ' + super.s; } both() { super.x += '!'; return [super.x, this.w]; } }
const b = new B(); console.log(hot(() => b.x), hot((i) => { b.x = i; return b.w; }), hot(() => B.s), hot(() => b.both()));
console.log(hot(() => Reflect.get(proto, 'x', { v: 'otro' })), hot((i) => { const r = { }; Reflect.set(proto, 'x', i, r); return r.v; }), hot(() => Reflect.get(b, 'x', { v: 9 })));
const through = new Proxy(o, {}), seen = new Proxy(proto, { get(t, k, r) { return k === 'x' ? Reflect.get(t, k, { v: 'visto' }) : t[k]; } });
o.v = 'directo'; console.log(hot(() => read(through)), hot(() => read(seen)), hot((i) => { write(through, i); return o.v; }), hot(() => read({ __proto__: seen })));
// En el mismo sitio, muchas clases de objeto.
const many = Array.from({ length: 14 }, (_, i) => i % 3 === 0 ? { ['p' + i]: 1, x: i } : i % 3 === 1 ? { ['p' + i]: 1, get x() { return i; }, set x(v) { this.y = v; } } : { __proto__: { ['p' + i]: 1, get x() { return this.v; }, set x(v) { this.v = v; } }, v: i });
console.log(hot((i) => read(many[i % 14]), 2000), many.map(read).join(), hot((i) => write(many[i % 14], i), 2000), many.map(read).join());
// Con privados, estáticos y nombres calculados.
class P { #v = 1; get #x() { return this.#v; } set #x(v) { this.#v = v; } get ['x']() { return ++this.#x; } static #s = 5; static get s() { return P.#s++; } bad() { return attempt(() => this.#only); } set #only(v) { } }
const p = new P(); console.log(hot(() => p.x), hot(() => P.s), hot(() => p.bad()), hot(() => attempt(() => read({ __proto__: p }))));
// Un getter que llama a otros, con argumentos que sobreviven, y el recolector de por medio.
const nested = { get a() { return [this.b, this.b]; }, get b() { return { c: this.c }; }, get c() { return 'c' + this.d; }, get d() { return [1, 2].map((x) => x * this.e).join(); }, get e() { return 3; } };
console.log(hot((i) => { const keep = { i }, r = nested.a; if (i % 100 === 0) globalThis.gc?.(); return [keep.i, r[0].c, r[1].c]; }));
console.log(hot((i) => { const f = (...all) => all.join(); return f(o.x, read(noisy), i, nested.e, `${nested.c}`, [nested.e].length); }));
console.log([3, 1, 2].map((v) => ({ get x() { return v; } })).sort((a, b) => a.x - b.x).map(read));
