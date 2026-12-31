// Todas las formas del constructor y de `Date.UTC`, y en qué orden se convierten los argumentos.
const ver = (...fechas) => console.log(...fechas.map((d) => (Number.isNaN(+d) ? 'no válida' : d.toISOString())));
const orden = [];
const n = (nombre, valor) => ({ valueOf() { orden.push(nombre); return valor; }, toString() { orden.push(nombre + ' texto'); return String(valor); } });
const probar = (f) => { try { console.log(f()); } catch (e) { console.log(String(e)); } };

ver(new Date(0), new Date(-1), new Date(1.9), new Date(-1.9), new Date(8.64e15), new Date(8.64e15 + 1), new Date(-8.64e15), new Date(-8.64e15 - 1));
ver(new Date(NaN), new Date(Infinity), new Date(undefined), new Date(null), new Date(true), new Date(''), new Date('5'), new Date([2020, 1]), new Date({}));
ver(new Date(new Date(5)), new Date(new Date(NaN)), new Date(new String('2020-01-01')), new Date(new Number(7)), new Date('0x10'), new Date(-0));
console.log(Object.is(new Date(-0).getTime(), 0), Object.is(new Date(-0.5).getTime(), 0), Object.is(Date.UTC(1970, 0, 1, 0, 0, 0, -0), 0));

// Una fecha se copia sin preguntarle nada, aunque se le haya cambiado la forma de convertirse.
const rara = new Date(1234);
rara[Symbol.toPrimitive] = rara.valueOf = rara.toString = () => { throw new Error('no hay que llamar'); };
ver(new Date(rara), new Date({ [Symbol.toPrimitive]: (h) => { orden.push(h); return 99; } }));

ver(new Date(2020, 0), new Date(2020, 11, 31, 23, 59, 59, 999), new Date(2020, 12), new Date(2020, -1), new Date(2020, 0, 0), new Date(2020, 1, 30), new Date(2020, 0, 1, 25, 61, 61, 1001));
ver(new Date(0, 0), new Date(99, 0), new Date(100, 0), new Date(-1, 0), new Date(99.9, 0), new Date(-0.5, 0), new Date('70', '5', '3'));
ver(new Date(2020, NaN), new Date(NaN, 1), new Date(2020, 0, undefined), new Date(2020, undefined), new Date(2020, 0, 1, Infinity), new Date(2020, 0, 1, 0, 0, 0, 1e300));
ver(new Date(275760, 8, 12, 19), new Date(275760, 8, 12, 19, 0, 0, 1), new Date(-271821, 3, 19, 19, 3, 44), new Date(-271821, 3, 19, 19, 3, 43), new Date(1970, 0, 1e8), new Date(1970, 0, 1e8 + 2));
ver(new Date(n('año', 2020), n('mes', 1), n('día', 2), n('hora', 3), n('minuto', 4), n('segundo', 5), n('ms', 6), n('sobra', 7)), new Date(n('solo', 8)));
console.log(orden.splice(0).join());

console.log(Date.UTC(), Date.UTC(2020), Date.UTC(99), Date.UTC(-1), Date.UTC(100), Date.UTC(99.9), Date.UTC(NaN), Date.UTC(-0.5), Date.UTC(1970, 0, 1, 0, 0, 0, 1e300), Date.UTC(275760, 8, 13), Date.UTC(275760, 8, 13, 0, 0, 0, 1));
console.log(Date.UTC(n('a', 2020), n('b', 1), n('c', 1), n('d', 1), n('e', 1), n('f', 1), n('g', 1), n('h', 1)), orden.splice(0).join());

probar(() => new Date(Symbol('s')));
probar(() => new Date(1n));
probar(() => new Date(2020, 1n));
probar(() => new Date(2020, Symbol('s')));
probar(() => Date.UTC(Symbol('s')));
probar(() => new Date({ valueOf() { throw new RangeError('mío'); } }, n('no llega', 1)));
probar(() => new Date({ [Symbol.toPrimitive]: () => ({}) }));
console.log(orden.join());

// Subclases, y `new.target` de otra parte.
class Vieja extends Date { constructor(...a) { super(...a); this.extra = a.length; } edad() { return 2024 - this.getUTCFullYear(); } }
const v = new Vieja(2000, 5);
console.log(v.edad(), v.extra, v instanceof Date, Object.prototype.toString.call(v), JSON.stringify(v), +new Date(v) === +v);
function Otra() {} Otra.prototype = { otra: 1 };
const o = Reflect.construct(Date, [5], Otra);
console.log(o.otra, Date.prototype.getTime.call(o), Object.getPrototypeOf(o) === Otra.prototype);
Otra.prototype = 3;
console.log(Object.getPrototypeOf(Reflect.construct(Date, [5], Otra)) === Date.prototype);
