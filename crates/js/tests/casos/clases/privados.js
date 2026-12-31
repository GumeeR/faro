class Counter {
  #n = 0; static #instances = 0; #log = [];
  constructor() { Counter.#instances++; }
  inc() { this.#n++; this.#log.push(this.#n); return this; }
  #secret(x) { return x * this.#n; }
  use(x) { return this.#secret(x); }
  get #double() { return this.#n * 2; }
  set #double(v) { this.#n = v / 2; }
  half(v) { this.#double = v; return this.#double; }
  static total() { return Counter.#instances; }
  static has(o) { return #n in o; }
  static read(o) { return o.#n; }
  equals(o) { return this.#n === o.#n; }
  static async #sa() { return 'sa'; } static callSa() { return Counter.#sa(); }
  *#gen() { yield* this.#log; } all() { return [...this.#gen()]; }
}
const c = new Counter().inc().inc(); console.log(c, c.use(10), c.half(8), c.equals(new Counter()), Counter.total(), Counter.has(c), Counter.has({}), c.all(), Object.getOwnPropertyNames(c), JSON.stringify(c)); Counter.callSa().then(console.log);
for (const [k, f] of Object.entries({ 'leer de otro': () => Counter.read({}), 'leer de null': () => Counter.read(null), 'in primitivo': () => Counter.has(5), 'método ajeno': () => Counter.prototype.use.call({}, 1), 'accessor ajeno': () => Counter.prototype.half.call({}, 1) })) try { console.log(k, f()); } catch (e) { console.log(k, e.name, e.message); }
class W { #m() { } get #g() { return 1; } set #s(v) { } #f = 1; t(k) { switch (k) { case 0: this.#m = 1; break; case 1: this.#g = 1; break; case 2: return this.#s; case 3: return this.#f(); case 4: return this.#m.name + this.#m.length; case 5: delete this.x?.#f; } } } for (let i = 0; i < 5; i++) try { console.log(i, new W().t(i)); } catch (e) { console.log(i, e.name, e.message); }
class Outer { #x = 'fuera'; inner() { const self = this; return new (class { #x = 'dentro'; both() { return this.#x + self.y(); } })().both(); } y() { return this.#x; } } console.log(new Outer().inner()); class Sub extends Counter { #n = 100; own() { return this.#n; } } const s = new Sub().inc(); console.log(s.own(), Counter.read(s));
class Returns { constructor(o) { return o; } } class Stamp extends Returns { #brand = 'marca'; static read(o) { return o.#brand; } static is(o) { return #brand in o; } } const plain = {}; new Stamp(plain); console.log(Stamp.is(plain), Stamp.read(plain), Object.keys(plain)); try { new Stamp(plain); } catch (e) { console.log(e.name, e.message); }
const px = new Proxy(c, {}); try { Counter.read(px); } catch (e) { console.log(e.name, e.message); } const frozen = Object.freeze(new Counter()); frozen.inc(); console.log(Counter.read(frozen)); class Ops { #a = 1; #o = { f() { return this.v; }, v: 'v' }; #u; run() { this.#a += 5; this.#a **= 2; this.#u ??= 'def'; this.#u &&= this.#u + '!'; [this.#a, this.b] = [this.#a + 1, 2]; ({ q: this.#o.v } = { q: 'w' }); return [this.#a++, ++this.#a, this.#u, this.#o.f(), this?.#a, this.#o?.v, null?.x]; } static q(o) { return o?.#a; } } console.log(new Ops().run(), Ops.q(null));
for (const code of ['class X { #a; #a; }', 'class X { m() { this.#b; } }', '({}).#a', 'class X { #a; m() { delete this.#a; } }', 'class X { get #a() {} set #a(v) {} }', 'class X { get #a() {} get #a() {} }', 'class X { get #a() {} static set #a(v) {} }', 'class X extends Object { m() { super.#a; } #a; }', 'class X { #a; m() { #a; } }', 'class X { #a; m() { return #a in #a in this; } }']) try { eval(code); console.log('ok', code); } catch (e) { console.log(code, '→', e.name, e.message); }
