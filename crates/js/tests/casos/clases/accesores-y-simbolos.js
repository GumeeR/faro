class Temp {
  #c = 0;
  static fromF(f) { const t = new Temp(); t.f = f; return t; }
  get c() { return this.#c; }
  set c(v) { if (typeof v !== 'number') throw new TypeError('número'); this.#c = v; }
  get f() { return this.#c * 9 / 5 + 32; }
  set f(v) { this.#c = (v - 32) * 5 / 9; }
}
const t = Temp.fromF(212);
console.log(t.c, t.f, (t.c = 10, t.f), 'c' in t, Object.hasOwn(t, 'c'));
try { t.c = 'x'; } catch (e) { console.log(e.message); }
class Even { static [Symbol.hasInstance](n) { return n % 2 === 0; } }
console.log(2 instanceof Even, 3 instanceof Even);
class Range {
  constructor(a, b) { Object.assign(this, { a, b }); }
  *[Symbol.iterator]() { for (let i = this.a; i <= this.b; i++) yield i; }
  get [Symbol.toStringTag]() { return 'Range'; }
  [Symbol.toPrimitive](hint) { return hint === 'number' ? this.b - this.a : `${this.a}..${this.b}`; }
  get [Symbol.isConcatSpreadable]() { return true; }
  get length() { return 2; }
  get 0() { return this.a; }
  get 1() { return this.b; }
}
const r = new Range(1, 4);
console.log([...r], `${r}`, +r, Object.prototype.toString.call(r), [0].concat(r), Math.max(...r), new Set(r).size, r);
class Lazy {
  get value() {
    const v = Math.sqrt(16);
    Object.defineProperty(this, 'value', { value: v, enumerable: true });
    return v;
  }
}
const z = new Lazy();
console.log(Object.keys(z), z.value, Object.keys(z), z.value);
class Pair { static get [Symbol.species]() { return Array; } }
console.log(Pair[Symbol.species] === Array);
class Multi {
  get a() { return 1; }
  get a() { return 2; }
  m() { return 1; }
  m() { return 2; }
  static q = 1;
  static q = 2;
}
console.log(new Multi().a, new Multi().m(), Multi.q);
class Half { get only() { return 'g'; } }
class Rest extends Half { set only(v) { this.w = v; } }
const h = new Rest();
h.only = 1;
console.log(h.only, h.w);
class Both { get x() { return this._x ?? 'vacío'; } set x(v) { this._x = v; } }
const b = new Both();
b.x += '+';
b.x ||= 'no';
console.log(b.x, b);
console.log(Object.entries(Object.getOwnPropertyDescriptors(Both.prototype)).map(([k, d]) => [
  k, typeof d.get, d.enumerable, d.configurable, d.writable,
].join(':')));
