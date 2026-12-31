// Quedarse sin pila tiene que ser siempre un RangeError que se puede capturar, venga por donde venga, y después todo sigue funcionando.
const t = (name, f) => {
  let result;
  try { result = typeof f(); } catch (e) {
    result = e instanceof RangeError ? e.name + ': ' + e.message : 'otro: ' + e;
  }
  console.log(name, '→', result, [1, 2, 3].map(x => x * 2).join());
};
t('función', () => { (function f() { return f() + 1; })(); });
t('mutua', () => { const a = () => b(), b = () => a(); a(); });
t('método', () => { const o = { m() { return this.m(); } }; o.m(); });
t('get', () => { const o = { get x() { return this.x; } }; o.x; });
t('set', () => { const o = { set x(v) { this.x = v; } }; o.x = 1; });
t('constructor', () => { class C { constructor() { new C(); } } new C(); });
t('super', () => { class C { constructor() { new D(); } } class D extends C { } new D(); });
t('campo', () => { class C { x = new C(); } new C(); });
t('toString', () => { const o = { toString() { return '' + this; } }; return `${o}`; });
t('valueOf', () => { const o = { valueOf() { return +this; } }; return +o; });
t('toPrimitive', () => { const o = { [Symbol.toPrimitive]() { return this * 1; } }; return o - 1; });
t('por defecto', () => { const f = (a = f()) => a; f(); });
t('desestructurar', () => { const f = ({ a = f({}) }) => a; f({}); });
t('generadora', () => { function* g() { yield* g(); } [...g()]; });
t('apply', () => { const f = () => f.apply(null, []); f(); });
t('call', () => { const f = () => f.call(); f(); });
t('bind', () => { let f = () => g(), g = f.bind(); g(); });
t('Reflect', () => { const f = () => Reflect.apply(f, null, []); f(); });
t('map', () => { const f = () => [1].map(f); f(); });
t('sort', () => { const f = () => [1, 2].sort(f); f(); });
t('reduce', () => { const f = () => [1, 2].reduce(f); f(); });
t('forEach de Map', () => { const f = () => new Map([[1, 1]]).forEach(f); f(); });
t('replace', () => { const f = () => 'a'.replace('a', f); f(); });
t('Array.from', () => { const f = () => Array.from([1], f); f(); });
t('proxy get', () => { const p = new Proxy({}, { get(o, k) { return p[k]; } }); p.x; });
t('proxy como prototipo de sí mismo', () => { const p = new Proxy({}, {}); Object.setPrototypeOf(p, p); });
t('proxy en su cadena', () => { const o = {}; const p = new Proxy(o, {}); o.__proto__ = p; return o.x; });
t('hasInstance', () => { const C = { [Symbol.hasInstance](x) { return x instanceof C; } }; return 1 instanceof C; });
t('iterador', () => { const o = { [Symbol.iterator]() { return [...o]; } }; [...o]; });
t('JSON.parse', () => { const f = () => JSON.parse('[1]', f); f(); });
t('eval', () => { globalThis.recur = () => (0, eval)('recur()'); recur(); });
t('eval directo', () => { const f = () => eval('f()'); f(); });
t('new Function', () => { globalThis.recur = () => new Function('recur()')(); recur(); });
t('defineProperty', () => {
  const p = new Proxy({}, { defineProperty(o, k, d) { return Reflect.defineProperty(p, k, d); } });
  p.x = 1;
});
t('getter en desestructuración', () => { const o = { get a() { const { a } = o; return a; } }; const { a } = o; });
t('captura y sigue', () => {
  let depth = 0;
  const f = () => { depth++; try { f(); } catch (e) { depth--; throw e; } };
  try { f(); } catch { }
  if (depth) throw depth;
  return depth;
});
t('captura en cada nivel', () => {
  let n = 0;
  const f = d => { try { f(d + 1); } catch { n++; } };
  f(0);
  return n > 100 ? n : 'pocos';
});
t('finally en cada nivel', () => {
  let n = 0;
  const f = () => { try { f(); } finally { n++; } };
  try { f(); } catch { }
  return n > 100 ? n : 'pocos';
});
t('toString de un array anidado', () => { const a = []; a[0] = a; return String(a) === '' ? 0 : 'mal'; });
t('join de arrays muy hondos', () => { let a = []; for (let i = 0; i < 1e5; i++) a = [a]; return a.join(); });
t('flat sin fondo', () => { const a = []; a[0] = a; return a.flat(Infinity); });
delete globalThis.recur;
(async () => { const g = async n => (n ? g(n - 1) : 'hondo'); console.log(await g(2000)); })();
