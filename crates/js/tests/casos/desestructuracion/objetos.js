const src = { a: 1, b: { c: [2, 3] }, 'con guion': 4, 5: 'cinco', n: null, u: undefined };
const {
  a, b: { c: [c0, c1] }, 'con guion': guion, 5: cinco, n = 'n', u = 'u', z = 'z', ['a' + '']: comp, ...rest
} = src;
console.log(a, c0, c1, guion, cinco, n, u, z, comp, rest);
let x, y;
({ x, y = 2 } = { x: 1 });
console.log(x, y);
({ x: y, y: x } = { x, y });
console.log(x, y);
const o = {};
({ a: o.p, b: { c: o['q'] }, ...o.r } = src);
console.log(o);
const { length, 0: ch, [Symbol.iterator]: it } = 'hola';
console.log(length, ch, typeof it);
const { toFixed } = 5;
console.log(toFixed.call(1.5, 1));
const { } = 5;
const { ...copy } = [1, 2];
console.log(copy);
const { ...str } = 'ab';
console.log(str);
const { a: a1, a: a2 } = src;
console.log(a1, a2);
const { w: { k } = { k: 'anidado' } } = {};
console.log(k);
function f({ a, b: { c } = { c: 'c' }, ...others } = { a: 'A' }) { return [a, c, others]; }
console.log(f(), f({}), f({ a: 1, b: { c: 2 }, d: 3 }));
const fn = ({ x = 1, y = x + 1 } = {}) => [x, y];
console.log(fn(), fn({ y: 5 }), fn({ x: undefined }));
class P { #h = 1; vis = 2; get acc() { return 3; } }
const { ...inst } = new P();
console.log(inst);
const { acc } = new P();
console.log(acc);
const proto = Object.create({ heredada: 1 }, { propia: { value: 2, enumerable: true }, oculta: { value: 3 } });
const { heredada, oculta, ...own } = proto;
console.log(heredada, oculta, own);
const s = Symbol('s');
const { [s]: sv, ...noSym } = { [s]: 1, [Symbol.for('t')]: 2, a: 3 };
console.log(sv, noSym);
const log = [];
const spy = new Proxy({ a: 1, b: undefined, d: 4 }, {
  get(t, k) { log.push('get ' + String(k)); return t[k]; },
  ownKeys(t) { log.push('ownKeys'); return Reflect.ownKeys(t); },
  getOwnPropertyDescriptor(t, k) { log.push('gopd ' + String(k)); return Reflect.getOwnPropertyDescriptor(t, k); },
  has(t, k) { log.push('has ' + String(k)); return k in t; },
});
const { a: s1, b: s2 = log.push('defecto'), [(log.push('clave'), 'c')]: s3, ...s4 } = spy;
console.log(log.join(', '), s4);
for (const [name, g] of Object.entries({
  null: () => { const { a } = null; },
  undefined: () => { const { a } = undefined; },
  vacío: () => { const { } = null; },
  calculada: () => { const { [name]: a } = null; },
  asignar: () => { let a; ({ a } = null); },
  anidado: () => { const { a: { b } } = { a: null }; },
  anidado2: () => { const { a: { b } } = {}; },
  parámetro: () => (({ a }) => a)(),
  'parámetro anidado': () => (({ a: { b } }) => b)({}),
  resto: () => { const { ...r } = null; },
  'for of': () => { for (const { a } of [null]); },
  catch: () => { try { throw null; } catch ({ message }) { } },
})) try { g(); console.log(name, 'ok'); } catch (e) { console.log(name + ':', e.name, e.message); }
let q;
if (({ q } = { q: 5 }).q) console.log(q);
console.log(({ q } = { q: 6, r: 7 }).r);
({ q: q = 'def' } = {});
console.log(q);
var { v1, v1: v2 } = { v1: 1 };
console.log(v1, v2);
const { default: d, if: i, class: k2 } = { default: 1, if: 2, class: 3 };
console.log(d, i, k2);
try { throw { code: 5, info: ['i'] }; } catch ({ code, info: [i0], falta = 'f' }) { console.log(code, i0, falta); }
let { name: fnName } = function nombre() { };
console.log(fnName);
({ f: fnName = () => { } } = {});
console.log(fnName.name);
({ fnName = () => { } } = {});
console.log(fnName.name);
