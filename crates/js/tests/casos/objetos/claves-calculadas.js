// Escribir con una clave que se calcula: cada caso se repite hasta que el motor recuerda dónde está cada cosa, y después cambia algo.
const veces = (f) => { let r; for (let i = 0; i < 300; i++) r = f(i); return r; };
const error = (f) => { try { return f(); } catch (e) { return e.constructor.name + ': ' + e.message; } };
const todo = (o) => Reflect.ownKeys(o).map((k) => { const d = Object.getOwnPropertyDescriptor(o, k); return String(k) + '=' + ('value' in d ? String(d.value) : 'get') + (d.writable ? 'w' : '') + (d.enumerable ? 'e' : '') + (d.configurable ? 'c' : ''); }).join(' ');
const pon = (o, k, v) => { o[k] = v; return o[k]; };
const estricta = function (o, k, v) { 'use strict'; o[k] = v; return o[k]; };
const [a, b, c] = ['a', 'b', 'c'];

{ const o = { a: 1, b: 2 }; veces((i) => pon(o, i & 1 ? a : b, i)); pon(o, c, 3); pon(o, a, undefined); console.log(todo(o)); }
{ // Cada una con su orden, y borrar y volver a poner la deja al final.
  const o = {}; for (const k of ['z', 'y', 'x', 'w']) o[k] = k; delete o[['y'][0]]; pon(o, 'y', 'otra'); pon(o, '7', 7); pon(o, '-1', -1); console.log(todo(o)); }
{ const o = { a: 1 }; veces((i) => pon(o, a, i)); Object.defineProperty(o, 'a', { writable: false }); console.log(pon(o, a, 9), error(() => estricta(o, a, 9)), todo(o)); }
{ const o = Object.freeze({ a: 1 }); console.log(pon(o, a, 2), pon(o, b, 2), error(() => estricta(o, a, 2)), '|', error(() => estricta(o, b, 2))); }
{ const o = { a: 1 }; veces((i) => pon(o, a, i)); Object.preventExtensions(o); console.log(pon(o, a, 5), pon(o, b, 5), error(() => estricta(o, b, 2))); }
{ const o = Object.seal({ a: 1 }); console.log(pon(o, a, 5), pon(o, b, 5), todo(o)); }
{ // Los prototipos, antes y después de que se recuerde.
  const abuelo = {}, padre = Object.create(abuelo), nuevo = () => Object.create(padre);
  console.log(veces((i) => todo((pon(nuevo(), a, i), nuevo()))) + '.', veces((i) => { const o = nuevo(); pon(o, a, i); return todo(o); }));
  const visto = []; Object.defineProperty(abuelo, 'a', { set(v) { visto.push(v); }, get() { return 'de arriba'; }, configurable: true });
  const o = nuevo(); console.log(pon(o, a, 1), visto.join(), todo(o) + '.');
  Object.defineProperty(padre, 'a', { value: 'fija', writable: false, configurable: true });
  const p = nuevo(); console.log(pon(p, a, 1), error(() => estricta(p, a, 1)), todo(p) + '.');
  Object.defineProperty(padre, 'a', { value: 'suelta', writable: true, configurable: true });
  const q = nuevo(); console.log(pon(q, a, 1), padre.a, todo(q));
  delete padre.a; delete abuelo.a; const r = nuevo(); console.log(pon(r, a, 2), todo(r));
  Object.defineProperty(padre, 'a', { get() { return 'solo leer'; } }); const s = nuevo(); console.log(pon(s, a, 2), error(() => estricta(s, a, 2)));
}
{ const o = { set a(v) { this.b = v * 2; }, get a() { return 'get'; } }; veces((i) => pon(o, a, i)); console.log(pon(o, a, 4), o.b); }
{ const dicho = [], p = new Proxy({}, { set(t, k, v, r) { dicho.push(`${String(k)}=${v}`); return Reflect.set(t, k, v); }, defineProperty(t, k, d) { dicho.push('define ' + k); return Reflect.defineProperty(t, k, d); } });
  const hijo = Object.create(p); pon(hijo, a, 1); pon(p, b, 2); console.log(dicho.join(), todo(hijo) + '.'); }
{ // Lo que se pone en `prototype` pasa a ser el prototipo de otros.
  function F() {} const viejo = new F(); const proto = { a: 'uno' }; pon(F, 'prototype', proto); const lee = (o) => o.a; const x = new F();
  veces(() => lee(x)); pon(proto, a, 'dos'); console.log(lee(x), viejo.a, x instanceof F); pon(proto, b, 1); console.log(x.b); pon(proto, 'hasOwnProperty', 3); console.log(x.hasOwnProperty); }
{ const f = function conNombre(x, y) {}; console.log(pon(f, 'name', 'otro'), pon(f, 'length', 5), error(() => estricta(f, 'name', 'otro')), pon(f, 'extra', 1), todo(f).replace(/prototype=\S+/, 'prototype')); const g = () => 0; pon(g, 'prototype', 4); pon(g, b, 1); console.log(todo(g)); }
{ const l = [1, 2, 3]; console.log(pon(l, 'length', 1), l.join(), pon(l, 'nombre', 1), pon(l, '4', 'x'), l.length, pon(l, '4294967295', 'no es un índice'), l.length, error(() => pon(l, 'length', -1))); }
{ const t = new Uint8Array(2); console.log(pon(t, 'NaN', 1), pon(t, '1.5', 1), pon(t, '-0', 1), pon(t, 'Infinity', 1), pon(t, '1e3', 1), pon(t, 'nombre', 1), pon(t, '1', 300), todo(t)); const h = Object.create(t); console.log(pon(h, 'NaN', 1), pon(h, 'otra', 1), todo(h)); }
{ const s = new String('ab'); console.log(pon(s, 'length', 9), pon(s, '0', 'z'), pon(s, '2', 'z'), pon(s, 'x', 1), error(() => estricta(s, 'length', 9)), todo(s)); }
(function () { pon(arguments, 'length', 9); pon(arguments, 'callee', 'nadie'); pon(arguments, a, 1); console.log(arguments.length, arguments.callee, arguments.a, todo(arguments)); })(1, 2);
{ const s = Symbol('s'), w = Symbol.iterator, o = { [s]: 1 }; veces((i) => pon(o, s, i)); pon(o, w, 2); console.log(todo(o)); }
{ // Muchas: deja de compartir su forma con otros objetos.
  const o = {}, n = Object.create(null); for (let i = 0; i < 2000; i++) { o['k' + i] = i; n['k' + i] = i; } for (let i = 0; i < 2000; i += 2) o['k' + i] = -i; for (let i = 0; i < 2000; i += 3) delete n['k' + i]; for (let i = 0; i < 2000; i += 9) n['k' + i] = 'otra vez';
  let s = 0; for (const k in o) s += o[k]; console.log(s, Object.keys(o).length, Object.keys(n).length, Object.keys(n).slice(0, 3).join(), Object.keys(n).slice(-2).join(), n.k9, n.k3, n.k4, 'toString' in n); pon(n, '__proto__', 5); pon(o, '__proto__', null); console.log(Object.getPrototypeOf(n), n.__proto__, Object.getPrototypeOf(o), pon(o, '__proto__', 6), Object.keys(o).length); }
{ const o = {}; pon(o, '__proto__', { heredada: 1 }); console.log(o.heredada, todo(o) + '.'); }
{ // El orden en que pasan las cosas, y a qué no se puede escribir.
  const pasos = [], clave = { toString() { pasos.push('clave'); return 'a'; } }, o = { set a(v) { pasos.push('set ' + v); } }; o[clave] = (pasos.push('valor'), 1); console.log(pasos.join());
  console.log(error(() => { null[(pasos.push('no'), a)] = 1; }), '|', error(() => { undefined[a] = 1; }), pasos.length); let n = 5; pon(n, a, 1); console.log(n.a, error(() => estricta(5, a, 1)), '|', error(() => estricta('ab', 'length', 1)), '|', error(() => estricta(Symbol.iterator, a, 1))); }
{ class C { static a = 1; static get b() { return 2; } } console.log(pon(C, a, 3), pon(C, b, 3), error(() => estricta(C, b, 3)), error(() => estricta(C, 'prototype', {}))); }
{ globalThis[['una'][0]] = 1; console.log(una); globalThis[['una'][0]] = 2; console.log(una, pon(globalThis, 'undefined', 1), pon(globalThis, 'NaN', 1), error(() => estricta(globalThis, 'Infinity', 1))); una = 3; console.log(globalThis[['una'][0]], delete globalThis.una, typeof una); }
{ const o = {}; veces((i) => pon(o, a, i)); const m = new Map([[o, 1]]); pon(Object.prototype, 'llegada', 1); console.log(pon(o, 'llegada', 2), o.hasOwnProperty('llegada'), {}.llegada); delete Object.prototype.llegada; console.log({}.llegada, o.llegada, m.size); }
{ // En un objeto escrito con la clave calculada
  const hace = (k, v) => ({ x: 0, [k]: v, y: 1, get [k + '2']() { return v; } }); veces((i) => hace('k' + (i & 3), i)); console.log(todo(hace('x', 5)), '|', todo(hace('__proto__', 5)), '|', todo(hace('y', 7)), '|', todo(hace(3, 7))); }
