class Stack extends Array { top() { return this.at(-1); } static of2(...x) { return this.from(x); } }
const s = new Stack();
s.push(1, 2, 3);
console.log(
  s, s.top(), s.length, s.map(x => x * 2), s.slice(1).top(), Stack.of2(5) instanceof Stack, Array.isArray(s),
  JSON.stringify(s), [...s],
);
s.length = 1;
console.log(s);
console.log(new Stack(5).length, new Stack(1, 2));
class HttpError extends Error {
  constructor(status, message, options) { super(message, options); this.status = status; }
  get name() { return 'HttpError'; }
}
const e = new HttpError(404, 'no está', { cause: 'c' });
console.log(
  String(e), e.status, e.cause, e instanceof Error, Object.keys(e), Object.prototype.toString.call(e),
  e.stack.split('\n')[0],
);
class E2 extends TypeError { }
console.log(String(new E2('x')), new E2('x').name, new E2('x') instanceof TypeError, new E2('x').constructor.name);
class CountedMap extends Map { sets = 0; set(k, v) { this.sets = (this.sets ?? 0) + 1; return super.set(k, v); } }
const m = new CountedMap([['a', 1]]);
m.set('b', 2);
console.log(m, m.sets, m.get('a'), m.size);
class S2 extends Set { has(x) { return !super.has(x); } }
console.log(new S2([1]).has(1), new S2([1, 1]).size);
class P extends Promise { static made = 0; constructor(ex) { super(ex); P.made++; } }
const p = P.resolve(1);
console.log(p instanceof P, p.then(() => { }) instanceof P, P.made, P.all([]) instanceof P);
class F extends Function { constructor(...a) { super(...a); this.tag = 't'; } }
const f = new F('a', 'return a * 2');
console.log(f(4), f.tag, f instanceof F);
class O extends Object { constructor(a) { super(a); this.k = 1; } }
console.log(new O([1]), new O(5) instanceof O);
class N extends Number { toString() { return 'N' + super.toString(); } }
console.log(`${new N(5)}`, new N(5) + 1, new N(2) * 3);
class St extends String { get first() { return this[0]; } }
console.log(new St('hola').first, new St('hola').length, new St('ab') + 'c');
class Bo extends Boolean { }
console.log(new Bo(false) ? 'cierto' : 'falso', new Bo(true).valueOf());
class Sy extends Symbol { }
try { new Sy(); } catch (x) { console.log(x.name, x.message); }
class WM extends WeakMap { }
const k = {};
console.log(new WM([[k, 1]]).get(k));
class Px extends Proxy { }
try { new Px({}, {}); console.log('ok'); } catch (x) { console.log(x.name, x.message); }
class It extends Iterator { next() { return { done: this.d = !this.d ? false : true, value: 1 }; } }
console.log(new It() instanceof Iterator, new It()[Symbol.iterator]() instanceof It);
function Old() { Array.call(this); }
Old.prototype = Object.create(Array.prototype);
const old = new Old();
old.push(1);
console.log(old.length, Array.isArray(old), old instanceof Array);
function Reflecty() { return Reflect.construct(Array, [], Reflecty); }
Object.setPrototypeOf(Reflecty.prototype, Array.prototype);
Object.setPrototypeOf(Reflecty, Array);
const r = new Reflecty();
r.push(1);
console.log(Array.isArray(r), r.length, r instanceof Reflecty);
