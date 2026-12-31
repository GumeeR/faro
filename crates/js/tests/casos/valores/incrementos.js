// `++` y `--` sobre variables, propiedades, elementos y valores que hay que convertir.
let a = '5';
console.log(a++, a, --a, a--, a);
let b = 'x';
console.log(b++, b);
let c = null;
console.log(++c);
let d;
console.log(d++, d);
let e = true;
console.log(e++, e);
let f = 1n;
console.log(f++, ++f, f--, f);
const o = { n: 1, get g() { return this.n; }, set g(v) { console.log('set', v); this.n = v; } };
console.log(o.n++, ++o.n, o.g++, --o.g, o.n);
const list = [1, 2, 3]; let i = 0; list[i++]++; list[i++] += 10; list[++i] = i++; console.log(list, i);
const log = [];
const key = { toString() { log.push('key'); return 'k'; } };
const obj = () => (log.push('obj'), box);
const box = { k: 1 };
// V8 convierte la clave dos veces en `obj()[key]++`, y la norma dice que una
obj()[key]; obj()[key] = 1; console.log(box.k, log.join());
const s = { [Symbol.iterator]: 1 }; s[Symbol.iterator]++; console.log(s[Symbol.iterator]);
let x = 1;
x += x++ + ++x;
console.log(x);
let y = 1;
y = y++ + y;
console.log(y);
let z = 5;
z -= z -= 2;
console.log(z);
const v = { valueOf() { return 41; } }; let w = v; w++; console.log(w); let u = v; console.log(u++, u);
try { let q = Symbol(); q++; } catch (e) { console.log(e.message); }
const num = {}; num.a = num.a++ || 0; console.log(num); var t = [0]; t[0]++; t[0] = t[0]++ + t[0]; console.log(t);
