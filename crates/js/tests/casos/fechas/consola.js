// Cómo se enseñan las fechas.
const con = Object.assign(new Date(0), { x: 1 });
console.log(new Date(0), [new Date(NaN)], { d: new Date(1e12) }, con);
class Dia extends Date {}
class Marcada extends Date { get [Symbol.toStringTag]() { return 'marca'; } }
class Mia extends Date { toISOString() { return 'no se usa'; } toString() { return 'tampoco'; } }
console.log(new Dia(0), new Dia(NaN), new Marcada(0), new Mia(0), new Mia(NaN));
console.log([[[con]]], [[[new Date(0)]]], [[[/a/]]], [[[Object.assign(/a/, { x: 1 })]]], [[[new Dia(0)]]], [[[Object.assign(new Dia(0), { x: 1 })]]]);
console.log(Object.setPrototypeOf(new Date(0), null), Object.setPrototypeOf(new Date(NaN), null), Object.setPrototypeOf(Object.assign(new Date(0), { y: 2 }), null));
console.log(Object.assign(new Date(0), { [Symbol.toStringTag]: 'q' }), Object.create(new Date(0)), Object.assign(Object.create(Date.prototype), { a: 1 }));
console.log(Date, Date.prototype, Dia);
console.log('%s|%d|%i|%f|%j|%o|%O', new Date(0), new Date(5), new Date(5), new Date(5), new Date(0), new Date(0), new Date(0));
console.log('%s %s', con, new Dia(0));
console.log(new Map([[new Date(0), new Set([new Date(1)])]]), new Error('x', { cause: new Date(0) }).cause, Object(new Date(5)));
const ciclo = new Date(0); ciclo.yo = ciclo; console.log(ciclo);
try { null.x; } catch (e) { e.cuando = new Date(0); console.log(Object.entries(e)); }
