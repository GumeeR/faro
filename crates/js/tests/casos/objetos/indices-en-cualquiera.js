// Propiedades con índice en objetos de todas las clases: seguidas, desperdigadas, con atributos, selladas y congeladas.
const makers = {
  objeto: () => ({}), vacio: () => Object.create(null), lista: () => [], hueca: () => new Array(3),
  funcion: () => function () {}, flecha: () => () => 1, clase: () => class { x = 1; static y = 2; }, atada: () => (() => 1).bind(null),
  deRust: () => Math.max.bind(null, 1), generador: () => (function* () {})(), mapa: () => new Map([[1, 2]]), fecha: () => new Date(0),
  error: () => new Error('e'), patron: () => /x/g, texto: () => new String('ab'), numero: () => new Number(1), promesa: () => Promise.resolve(1),
  bufer: () => new ArrayBuffer(4), vista: () => new DataView(new ArrayBuffer(4)), octetos: () => new Uint8Array(4), debil: () => new WeakMap(),
  estricto: () => (function () { 'use strict'; return arguments; })('a', 'b'), enlazado: () => ((function (p, q) { return arguments; })('a', 'b', 'c')),
  hija: () => new (class extends Map { constructor() { super(); this[1] = 'hija'; } })(), lejana: () => new (class extends Array {})(2),
};
// Se pregunta por cada una: V8 no da en `Reflect.ownKeys` las de `arguments` que no se pueden enumerar.
const asked = [0, 1, 2, 3, 4, 5, 6, 7, 70, 2e6, 3e6];
const show = (object) => asked.filter((key) => Object.hasOwn(object, key)).map((key) => {
  const { value, get, writable: w, enumerable: e, configurable: c } = Object.getOwnPropertyDescriptor(object, key);
  return `${key}:${get ? 'get ' + object[key] : typeof value === 'object' ? 'objeto' : value}${w ? 'w' : ''}${e ? 'e' : ''}${c ? 'c' : ''}`;
}).join(' ');
const attempt = (action) => { try { const r = action(); return typeof r === 'object' || typeof r === 'function' ? 'objeto' : String(r); } catch (error) { return error.constructor.name; } };
const fill = (o, n) => { for (let i = 0; i < n; i++) o[i] = 'v' + i; };
const sum = (o, n) => { let s = ''; for (let i = 0; i < n; i++) s += o[i]; return s; };

for (const [name, make] of Object.entries(makers)) {
  const write = (o) => attempt(() => fill(o, 5));
  console.log(`== ${name}`);
  let o = make();
  console.log(write(o), show(o), sum(o, 6), 3 in o, Object.hasOwn(o, 9), o.length);
  console.log(attempt(() => delete o[4]), attempt(() => delete o[1]), show(o), Object.keys(o).join());
  console.log(attempt(() => { o[3e6] = 'lejos'; o[70] = 'cerca'; }), show(o), o.length);
  console.log(attempt(() => Object.defineProperty(o, 2, { value: 'fija', enumerable: false })), attempt(() => { o[2] = 'otra'; return o[2]; }), show(o));
  console.log(attempt(() => Object.defineProperty(o, 7, { get() { return this === o; }, configurable: true })), show(o), attempt(() => delete o[7]));
  const names = []; for (const key in o) names.push(key);
  console.log(names.join(), attempt(() => JSON.stringify(Object.entries(o).filter(([key]) => key < 100))));
  for (const level of ['preventExtensions', 'seal', 'freeze']) {
    for (const far of [false, true]) {
      o = make(); write(o); if (far) attempt(() => { o[2e6] = 'lejos'; });
      console.log(level, attempt(() => Object[level](o)), Object.isSealed(o), Object.isFrozen(o), show(o));
      console.log(attempt(() => { 'use strict'; o[0] = 'nuevo'; }), attempt(() => { 'use strict'; o[6] = 'mas'; }), attempt(() => { 'use strict'; delete o[1]; }), show(o));
    }
  }
  o = make();
  console.log(attempt(() => Array.prototype.push.call(o, 'x', 'y')), show(o), attempt(() => Array.prototype.indexOf.call(o, 'y')), attempt(() => Array.prototype.pop.call(o)), show(o));
  // Quien hereda de uno así encuentra lo suyo, y una lista con huecos también.
  o = make(); write(o);
  const heir = Object.create(o), list = [, 'propio', ,];
  Object.setPrototypeOf(list, o);
  console.log(attempt(() => sum(heir, 3)), attempt(() => sum(list, 4)), attempt(() => { heir[0] = 'suyo'; return heir[0] + o[0]; }), show(heir));
}

// Una función puede cambiar sus propias propiedades mientras se ejecuta.
function busy(n) {
  busy[n] = n; busy[n % 7] += 1; if (n === 30 && !Object.isFrozen(busy)) Object.defineProperty(busy, 3, { get: () => 'g', configurable: true });
  if (n === 40) delete busy[3]; if (n === 50) Object.freeze(busy);
  if (n < 60) busy(n + 1);
  return Object.keys(busy).length + ' ' + busy[0] + ' ' + busy[50] + ' ' + busy[51];
}
for (let i = 0; i < 3; i++) console.log(busy(0), Object.isFrozen(busy));
class Fields { static count = 0; a = Fields[0] = ++Fields.count; b = (Fields[1] ?? 0) + 1; constructor() { Fields[1] = this.b; } }
for (let i = 0; i < 80; i++) new Fields();
console.log(Fields[0], Fields[1], show(Fields), JSON.stringify(new Fields()));

// El mismo sitio del programa ve pasar objetos de todas las clases.
const all = Object.values(makers).map((make) => { const o = make(); attempt(() => fill(o, 3)); return o; });
const readAll = (o, i) => o[i], writeAll = (o, i, v) => { o[i] = v; };
for (let round = 0; round < 100; round++) for (const o of all) { attempt(() => writeAll(o, round % 3, round)); readAll(o, round % 4); }
console.log(all.map((o) => `${String(readAll(o, 0))}${String(readAll(o, 1))}${String(readAll(o, 3))}`).join(' '));
