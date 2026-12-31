// La recursión sin fin por caminos que pasan por el código nativo: siempre un RangeError que se puede capturar.
const attempt = (name, f) => {
  try { console.log(name, 'termina', typeof f()); } catch (e) {
    console.log(name, e instanceof RangeError ? 'RangeError: ' + e.message : 'otro: ' + String(e));
  }
};
const self = f => { const o = {}; o.f = () => f(o); return o.f; };
attempt('getter', () => { const o = { get x() { return this.x; } }; return o.x; });
attempt('setter', () => { const o = { set x(v) { this.x = v; } }; o.x = 1; });
attempt('toString', () => { const o = { toString() { return '' + this; } }; return String(o); });
attempt('valueOf', () => { const o = { valueOf() { return +this; } }; return o * 2; });
attempt('toPrimitive', () => { const o = { [Symbol.toPrimitive]() { return `${this}`; } }; return `${o}`; });
attempt('toJSON', () => { const o = { toJSON() { return JSON.stringify(this); } }; return JSON.stringify(o); });
attempt('proxy que se tiene por prototipo', () => {
  const target = {};
  const p = new Proxy(target, {});
  Object.setPrototypeOf(target, p);
  return p.nada;
});
attempt('trampa get', () => { const p = new Proxy({}, { get: (t, k, r) => r[k] }); return p.x; });
attempt('trampa has', () => { const p = new Proxy({}, { has: (t, k) => k in p }); return 'x' in p; });
attempt('trampa ownKeys', () => { const p = new Proxy({}, { ownKeys: () => Object.keys(p) }); return Object.keys(p); });
attempt('trampa apply', () => { const p = new Proxy(() => {}, { apply: () => p() }); return p(); });
attempt('trampa construct', () => { const p = new Proxy(class {}, { construct: () => new p() }); return new p(); });
attempt('constructor', () => { class A { x = new A(); } return new A(); });
attempt('constructor derivado', () => {
  class A { constructor() { return new B(); } }
  class B extends A {}
  return new B();
});
attempt('sort', () => { const f = () => [1, 2].sort(f); return f(); });
attempt('map', () => { const f = () => [1].map(f); return f(); });
attempt('reduce', () => { const f = () => [1, 2].reduce(f); return f(); });
attempt('replace', () => { const f = () => 'a'.replace('a', f); return f(); });
attempt('forEach de un Map', () => { const m = new Map([[1, 1]]); const f = () => m.forEach(f); return f(); });
attempt('JSON.parse con función', () => { const f = () => JSON.parse('[1]', f); return f(); });
attempt('call', () => { const f = () => f.call(null); return f(); });
attempt('apply', () => { const f = () => f.apply(null, []); return f(); });
attempt('bind', () => { const f = () => f.bind()(); return f(); });
attempt('Reflect.apply', () => { const f = () => Reflect.apply(f, null, []); return f(); });
attempt('Reflect.construct', () => { function F() { return Reflect.construct(F, []); } return new F(); });
attempt('generador', () => { function* g() { yield* g(); } return g().next(); });
attempt('iterador', () => { const o = { [Symbol.iterator]: () => [...o] }; return [...o]; });
attempt('desestructurar', () => { const o = { get a() { const { a } = o; return a; } }; const { a } = o; return a; });
attempt('plantilla etiquetada', () => { const f = () => f`x`; return f(); });
attempt('eval', () => { const f = () => eval('f()'); return f(); });
attempt('new Function', () => { globalThis.again = () => new Function('return again()')(); return again(); });
attempt('instanceof', () => {
  class A { static [Symbol.hasInstance](v) { return v instanceof A; } }
  return {} instanceof A;
});
attempt('species', () => {
  class A extends Array { static get [Symbol.species]() { return new A(1).map(x => x); } }
  return new A(1).map(x => x);
});
attempt('concat', () => {
  const a = [1];
  Object.defineProperty(a, Symbol.isConcatSpreadable, { get: () => [].concat(a) });
  return [].concat(a);
});
attempt('flat de un array que se contiene', () => { const a = []; a.push(a); return a.flat(Infinity); });
attempt('join de un array que se contiene', () => { const a = [1]; a.push(a, 2); return a.join(); });
attempt('Error con stack', () => {
  const e = { get message() { return Error.prototype.toString.call(this); } };
  return Error.prototype.toString.call(e);
});
attempt('igualdad', () => { const a = { valueOf() { return a == 1; } }; return a == 1; });
attempt('mensaje de error', () => { const f = () => { try { null.x; } catch (e) { f(); } }; return f(); });
// Después de desbordarse, todo sigue funcionando, y se puede usar toda la pila otra vez.
let deepest = 0;
const down = n => { deepest = n; down(n + 1); };
try { down(0); } catch {}
const first = deepest;
try { down(0); } catch {}
console.log(first > 1000, Math.abs(first - deepest) < first / 10);
let finals = 0;
const cleanup = n => { try { return cleanup(n + 1); } finally { finals++; } };
try { cleanup(0); } catch (e) { console.log(e.name, finals > 1000); }
