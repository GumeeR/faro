globalThis.loose = 1;
let gas = 6000, seen = 0, tight = 1;
const arrayIterator = Object.getPrototypeOf([][Symbol.iterator]()), oldNext = arrayIterator.next;
const log = [];
function out(v) { if (log.length < 400) log.push(show(v, 0)); }
function show(v, depth) {
  switch (typeof v) {
    case "number": return Object.is(v, -0) ? "-0" : String(v);
    case "string": return JSON.stringify(v.length > 40 ? v.slice(0, 40) + "…" + v.length : v);
    case "bigint": return v + "n";
    case "symbol": return "símbolo";
    case "function": return "función";
    case "object": {
      if (v === null) return "null";
      if (v instanceof Error) return v.name + ": " + v.message;
      if (depth > 1) return "…";
      if (Array.isArray(v) || ArrayBuffer.isView(v)) {
        let s = "";
        for (let i = 0; i < v.length && i < 12; i++) s += (i in v ? show(v[i], depth + 1) : "hueco") + ",";
        return "[" + s + v.length + "]";
      }
      return "{" + Object.keys(v).slice(0, 12).map((k) => { let x; try { x = v[k]; } catch (e) { x = "!"; } return k + ":" + show(x, depth + 1); }).join() + "}";
    }
  }
  return String(v);
}
// Lo que se guarda no puede crecer sin fin: ni textos que se doblen ni arrays dentro de arrays, que al convertirlos en texto se multiplican.
function cut(x) { return typeof x === "string" ? (x.length > 24 ? x.length : x) : Array.isArray(x) ? x.length : x; }
function near(list, at) { return Array.isArray(list) && (at > 2000 || at === "length") ? 9 : at; }
class Base { constructor(x) { this.x = x; this.n = 1; } get twice() { return this.x * 2; } set twice(v) { this.x = v; } m(a) { return this.x + a; } static s(a) { return a | 0; } }
class Derived extends Base { #p = 3; constructor(x, y) { super(x); this.y = y; } m(a) { this.#p++; return super.m(a) - this.#p; } get p() { return this.#p; } }
class Echo { constructor(o) { return o; } }
function Old(x) { this.x = x; if (x === 13) return { x: "otro" }; }
Old.prototype.m = function (a) { return a === undefined ? this.x : a; };
Old.prototype.inherited = 5;
const proto = { inherited: 1, x: 100, m(a) { return a; } };
const tricky = { valueOf() { seen++; return seen & 15; }, toString() { seen++; return "t" + (seen & 3); } };
const thrower = { valueOf() { if (++seen % 3 === 0) throw new RangeError("valueOf"); return 4; } };
function* gen(n) { try { for (let i = 0; i < n; i++) { const got = yield i * 1.5; if (got) i += 1; } } finally { seen++; } return "fin"; }
const iterable = (n) => ({ [Symbol.iterator]() { let i = 0; return { next() { return { value: i, done: i++ >= n }; }, return() { seen += 2; return {}; } }; } });
const numbers = [0, 1, -1, 2, 3, 7, 31, 32, 33, 255, 256, 65535, 65536, 2147483647, -2147483648, 2147483648, 4294967295, 4294967296, 0.5, -0.5, 1.5, -0, NaN, Infinity, -Infinity, 1e10, 9007199254740991, 1e300, 5e-324, -3, 100];
const odd = [undefined, null, true, false, "", "5", "abc", "-0", tricky, thrower, [3], {}, 7n, Symbol.iterator, () => 1, NaN, 2.5, 12, "length", "x"];
const arrays = [
  [1, 2, 3, 4, 5, 6, 7, 8], [0.5, 1.5, -0, NaN, 1e9], [1, "a", null, undefined, { x: 1 }, 2.5, true, [1]], [1, , 3, , 5],
  [], [true, false, true], ["x", "yy", "zzz"], [2147483647, 2147483646, -2147483648], Object.freeze([1, 2, 3]), Array.from({ length: 40 }, (_, i) => i * 3),
];
const typed = [
  new Int8Array(8), new Uint8Array([1, 2, 3, 250, 255, 0, 9]), new Uint8ClampedArray(8), new Int16Array([1, -2, 32767, -32768]), new Uint16Array(6), new Int32Array([2147483647, -2147483648, 5, 0]),
  new Uint32Array([4294967295, 1, 2147483648]), new Float32Array([0.1, NaN, -0, 3]), new Float64Array([0.1, -0, 5, 1e300, NaN]), new BigInt64Array(3),
  new Uint8Array(new ArrayBuffer(16), 5, 6), new Int16Array(new ArrayBuffer(16, { maxByteLength: 32 })), new Uint8Array(0),
];
const objects = [
  { x: 1, y: 2 }, { y: 2, x: 1.5 }, { x: "s", y: 1, z: 3 }, new Base(4), new Derived(5, 6), new Old(7), Object.create(proto), Object.create(proto, { x: { value: 9, writable: true, enumerable: true, configurable: true } }),
  { get x() { seen++; return seen & 7; }, set x(v) { seen += 2; }, y: 0 }, Object.freeze({ x: 3, y: 4 }), [1, 2], Object.create(null), (function () { return arguments; })(1, 2, 3), function named(a, b) {}, new Proxy({ x: 1 }, {}),
  Object.create(Object.create(proto)), { x: 2147483647, y: -0 },
];
