// `arguments`: enlazado con los parámetros y sin enlazar, con sus elementos en una lista y en cualquier otro estado.
// Se pregunta por cada una: V8 no da en `Reflect.ownKeys` las que no se pueden enumerar.
const asked = [0, 1, 2, 3, 4, 5, 9, 1e6, 'length', 'callee'];
const show = (o) => asked.filter((key) => Object.hasOwn(o, key)).map((key) => {
  const { value, get, writable: w, enumerable: e, configurable: c } = Object.getOwnPropertyDescriptor(o, key);
  return `${key}:${get ? 'get' : typeof value === 'function' ? 'f' : value}${w ? 'w' : ''}${e ? 'e' : ''}${c ? 'c' : ''}`;
}).join(' ');
const strict = (o) => { 'use strict'; const out = []; for (const f of [() => { o[0] = 'n'; }, () => { o[9] = 'n'; }, () => { delete o[1]; }]) try { f(); out.push('bien'); } catch (e) { out.push(e.message); } return out.join(' | '); };
const changes = {
  nada: () => {}, escribe: (a) => { a[0] = 'A'; a[2] = 'C'; }, crece: (a) => { a[3] = 'D'; a[5] = 'F'; }, lejos: (a) => { a[1e6] = 'Z'; a[1] = 'B'; },
  borra: (a) => { delete a[0]; delete a[2]; a[0] = 'otra'; }, oculta: (a) => { Object.defineProperty(a, 0, { enumerable: false }); a[0] = 'oculto'; a[1] = 'B'; },
  acceso: (a) => { Object.defineProperty(a, 1, { get: () => 'get' }); }, fija: (a) => { Object.defineProperty(a, 0, { value: 'F', writable: false }); },
  fijaLibre: (a) => { Object.defineProperty(a, 2, { value: 'F', writable: false }); a[0] = 'A'; }, sella: (a) => Object.seal(a), congela: (a) => Object.freeze(a),
  cierra: (a) => Object.preventExtensions(a), vacia: (a) => { for (const k of Object.keys(a)) delete a[k]; a[0] = 'de nuevo'; },
  ordena: (a) => Array.prototype.reverse.call(a), longitud: (a) => { a.length = 1; }, mete: (a) => Array.prototype.push.call(a, 'D', 'E'), quita: (a) => Array.prototype.shift.call(a),
};
const functions = {
  enlazado(p, q) { const change = this; change(arguments); const before = show(arguments); p = 'P'; q = 'Q'; return [before, show(arguments), p, q, strict(arguments), [...arguments].join(), arguments.length]; },
  capturado(p, q) { const change = this, later = () => { p += '+'; return [p, q].join(); }; change(arguments); later(); return [show(arguments), later(), arguments[0], Object.keys(arguments).join(), strict(arguments)]; },
  estricto(p, q) { 'use strict'; const change = this; try { change(arguments); } catch (e) { return [e.message]; } p = 'P'; return [show(arguments), p, arguments[0], strict(arguments), arguments.length]; },
  conValores(p, q = 2) { const change = this; change(arguments); p = 'P'; return [show(arguments), p, arguments[0], strict(arguments), JSON.stringify(arguments)]; },
};
for (const [name, change] of Object.entries(changes)) for (const [kind, run] of Object.entries(functions)) for (const args of [[], ['a'], ['a', 'b', 'c']])
  console.log(name, kind, args.length, run.apply(change, args).join(' ; '));

// Leerlo en un bucle, que es lo corriente: todos, más de los que hay, y después de cambiar.
function total() { let s = 0; for (let i = 0; i < arguments.length; i++) s += arguments[i]; return s; }
function more(a, b) { let s = ''; for (let i = -1; i < 5; i++) s += arguments[i]; a = 'x'; for (let i = 0; i < 3; i++) s += arguments[i]; arguments[1] = 'y'; return s + b; }
let sum = 0, last; for (let i = 0; i < 300; i++) { sum += total(i, 1, 2.5) + total() + total(1, 2, 3, 4, 5, 6, 7); last = more(i, 2, 3); }
console.log(sum, last, Object.prototype.toString.call((function () { return arguments; })()));
const kept = []; function keep(a, b) { kept.push(arguments); return () => (a = a + b); }
const adders = []; for (let i = 0; i < 50; i++) adders.push(keep(i, 1, {})); for (const add of adders) { add(); add(); }
console.log(kept.map((o) => o[0]).join(), kept[9]);
