// `toLocaleString` de los arrays con tipo pasa el idioma y las opciones a cada elemento.
console.log(new Float64Array([1234.5, -0.25, NaN]).toLocaleString('en'), new Float64Array([1234.5, 6789]).toLocaleString('de', { minimumFractionDigits: 2 }));
console.log(new Uint8Array([1, 200]).toLocaleString('es', { style: 'currency', currency: 'EUR' }), new BigInt64Array([12345n, -1n]).toLocaleString('fr'), new Int8Array().toLocaleString('no_vale') === '');
const original = Number.prototype.toLocaleString;
Number.prototype.toLocaleString = function (...args) { 'use strict'; return `${this}:${args.length}:${args.map(String)}`; };
console.log(new Int8Array([1, 2]).toLocaleString(), new Int8Array([1]).toLocaleString('es', 5, 6), [1, 2].toLocaleString('es', 7));
Number.prototype.toLocaleString = original;
for (const f of [() => new Int8Array(1).toLocaleString('no_vale'), () => new Int8Array(1).toLocaleString('es', null), () => new Int8Array(1).toLocaleString('es', { style: 'x' })]) {
  try { console.log(f()); } catch (e) { console.log(String(e)); }
}
