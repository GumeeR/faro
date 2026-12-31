const t = f => { try { return f(); } catch (e) { return e.name + ': ' + e.message; } };
const S = Symbol.species;
const withSpecies = (K, species, items = [1, 2, 3, 4]) => { const a = new K(items); a.constructor = { [S]: species }; return a; };
const methods = { map: a => a.map(x => x), filter: a => a.filter(x => x > 1), slice: a => a.slice(1, 3), subarray: a => a.subarray(1, 3) };
const species = {
  otra: Uint16Array, flotante: Float32Array, nada: undefined, nulo: null, objeto: {}, numero: 5, flecha: () => 1, array: Array, plano: Object, bigint: BigInt64Array,
  corta: class extends Uint8Array { constructor(...a) { super(typeof a[0] === 'number' ? Math.max(0, a[0] - 1) : 0); } },
  larga: class extends Uint8Array { constructor(n) { super(typeof n === 'number' ? n + 3 : 9); } },
  separada: function (n) { const u = new Uint8Array(n); u.buffer.transfer(); return u; },
  misma: function () { return shared; }, lanza: function () { throw new RangeError('especie'); },
};
let shared;
for (const [name, value] of Object.entries(species)) for (const [method, run] of Object.entries(methods)) {
  shared = withSpecies(Uint8Array, value, [9, 8, 7, 6]);
  const a = name === 'misma' ? shared : withSpecies(Uint8Array, value);
  console.log(name, method, t(() => run(a)), t(() => a.join()));
}
const log = [];
class Logged extends Uint8Array { constructor(...a) { log.push(a.map(x => typeof x === 'object' ? x.constructor.name : x).join('/')); super(...a); } static get [S]() { log.push('species'); return this; } }
const l = new Logged([1, 2, 3]);
l.map(x => x); l.filter(x => x > 1); l.slice(1); l.subarray(1); l.subarray(1, 2); l.toReversed(); l.toSorted(); l.with(0, 1); Logged.from([1, 2]); Logged.of(1);
console.log(log.join(' '));
{ const b = new ArrayBuffer(4, { maxByteLength: 8 }); log.length = 0; const g = new Logged(b, 1); g.subarray(1); g.subarray(1, 2); g.subarray(1, undefined); console.log(log.join(' ')); }
for (const bad of [5, null, 'x']) { const a = new Uint8Array(2); a.constructor = bad; console.log(t(() => a.slice()), t(() => a.map(x => x)), t(() => a.subarray()), a.toSorted()); }
{ const a = new Uint8Array(2); a.constructor = undefined; console.log(a.slice(), a.map(x => 5)); }
console.log(Uint8Array[S] === Uint8Array, ArrayBuffer[S] === ArrayBuffer, Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array), S).get.name);
// La función de la especie encoge el original.
{ const b = new ArrayBuffer(8, { maxByteLength: 8 }), a = new Uint8Array(b); a.set([1, 2, 3, 4, 5, 6, 7, 8]); a.constructor = { [S]: function (n) { b.resize(4); return new Uint8Array(n); } }; console.log(t(() => a.slice(1, 7)), a); }
{ const b = new ArrayBuffer(8), a = new Uint8Array(b); a.constructor = { [S]: function (n) { b.transfer(); return new Uint8Array(n); } }; console.log(t(() => a.slice(1, 7)), t(() => a.slice())); }
// ArrayBuffer.
const buffers = { corta: function (n) { return new ArrayBuffer(n - 1); }, larga: function (n) { return new ArrayBuffer(n + 2); }, otra: function () { return {}; }, compartida: function (n) { return new SharedArrayBuffer(n); }, misma: function () { return own; }, separada: function (n) { const b = new ArrayBuffer(n); b.transfer(); return b; }, separa: function (n) { own.transfer(); return new ArrayBuffer(n); }, nada: undefined };
let own;
for (const [name, value] of Object.entries(buffers)) { own = new Uint8Array([1, 2, 3, 4]).buffer; own.constructor = { [S]: value }; console.log(name, t(() => own.slice(1, 3))); }
for (const [A, B] of [[Float64Array, BigInt64Array], [BigInt64Array, Float64Array]]) { const a = withSpecies(A, B, A === Float64Array ? [1, 2] : [1n, 2n]); console.log(t(() => a.subarray(0)), t(() => a.slice(0)), t(() => a.slice(2)), t(() => a.filter(() => false)), t(() => a.filter(() => true))); }
for (const bad of [5, null, 'x']) { const b = new ArrayBuffer(2); b.constructor = bad; console.log(t(() => b.slice())); }
