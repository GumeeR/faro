class Punto { constructor(x) { this.x = x; } toString() { return `P(${this.x})`; } valueOf() { return this.x; } }
const p = new Punto(3), q = new Punto(4);
console.log(
  `${p}`, p + q, p < q, p * 2, [p, q] + '', p == 3, p + '', String(p), JSON.stringify(p), { [p]: 1 }, Math.max(p, q),
);
class Dinero {
  constructor(n) { this.n = n; }
  [Symbol.toPrimitive](h) { return h === 'string' ? `$${this.n}` : this.n; }
}
const d = new Dinero(5);
console.log(`${d}`, d + 1, d * 2, d == 5, [d].join(), d > 4, { [d]: 1 }, 'x' + d);
const nul = Object.create(null);
nul.x = 1;
console.log(nul, 'x' in nul, Object.keys(nul));
try { nul + ''; } catch (e) { console.log(e.name, e.message); }
try { console.log(String(nul)); } catch (e) { console.log(e.name, e.message); }
const weird = { toString: () => null, valueOf: () => undefined };
console.log(weird + 1, `${weird}`, weird + '', weird == null);
console.log([undefined, null] + '', [[]] + '', [{}] + '', {} + [], (() => { }) + '', (function (a, /* c */ b) { return a; }) + '', class Z { m() { } } + '', Symbol('d').toString(), Math.max + '', (function () { }).bind() + '', {
  get a() { return 1; },
}.__lookupGetter__('a') + '', ({ async *x() { } }).x + '');
