// Índices salteados que se llenan y se vacían: lo guardado tiene que ser siempre lo mismo que en un objeto con nombres, que no tiene índices.
let semilla = 1;
const azar = (n) => { semilla = (semilla * 48271) % 2147483647; return semilla % n; };

/** Lo mismo que el objeto, con nombres en vez de índices. */
class Espejo {
  constructor(objeto) { this.objeto = objeto; this.nombres = {}; this.length = Array.isArray(objeto) ? objeto.length : -1; }
  pon(i, v) { this.objeto[i] = v; this.nombres['k' + i] = v; if (this.length >= 0) this.length = Math.max(this.length, i + 1); }
  quita(i) { delete this.objeto[i]; delete this.nombres['k' + i]; }
  define(i, v, enumerable) {
    Object.defineProperty(this.objeto, i, { value: v, enumerable, writable: true, configurable: true });
    Object.defineProperty(this.nombres, 'k' + i, { value: v, enumerable, writable: true, configurable: true });
    if (this.length >= 0) this.length = Math.max(this.length, i + 1);
  }
  acorta(n) {
    if (this.length < 0) return;
    this.objeto.length = this.length = n;
    for (const k of Object.getOwnPropertyNames(this.nombres)) if (k.slice(1) >= n) delete this.nombres[k];
  }
  /** Cuántas cosas no coinciden. */
  diferencias() {
    let mal = 0;
    const orden = (claves) => claves.map((k) => +k.slice(1)).sort((a, b) => a - b).join();
    if (this.length >= 0 && this.length !== this.objeto.length) mal++;
    const indices = Object.getOwnPropertyNames(this.objeto).filter((k) => k >= 0);
    if (indices.join() !== orden(Object.getOwnPropertyNames(this.nombres))) mal++;
    if (Object.keys(this.objeto).filter((k) => k >= 0).join() !== orden(Object.keys(this.nombres))) mal++;
    for (const i of indices) if (this.objeto[i] !== this.nombres['k' + i]) mal++;
    for (let n = 0; n < 20; n++) { const i = azar(6000); if (i in this.objeto !== 'k' + i in this.nombres) mal++; }
    return mal;
  }
}

const clases = {
  array: () => [], objeto: () => ({}), pedido: () => new Array(1500), argumentos: () => (function () { return arguments; })(1, 2, 3),
  enlazados: () => (function (a, b) { return arguments; })(1, 2, 3), función: () => () => {},
};
const pasos = {
  seguidos: (e) => { const desde = azar(3000), n = azar(600); for (let i = 0; i < n; i++) e.pon(desde + i, i); },
  atras: (e) => { const hasta = azar(2500); for (let i = Math.min(hasta, 500); i >= 0; i--) e.pon(hasta - i, i); },
  salteados: (e) => { const salto = 2 + azar(12), n = azar(300); for (let i = 0; i < n; i++) e.pon(i * salto, 'x' + i); },
  sueltos: (e) => { for (let i = 0; i < 40; i++) e.pon(azar(5000), i); },
  doblando: (e) => { for (let i = 0; i < 31; i++) e.pon(2 ** i, i); },
  lejanos: (e) => { for (let i = 0; i < 31; i++) e.quita(2 ** i); },
  quita: (e) => { const desde = azar(3000), n = azar(900); for (let i = 0; i < n; i++) e.quita(desde + i); },
  quitaYpon: (e) => { const i = azar(4000); for (let n = 0; n < 30; n++) { e.pon(i, n); e.quita(i); } },
  acorta: (e) => e.acorta(azar(3000)),
  vacia: (e) => e.acorta(0),
  define: (e) => e.define(azar(3000), 'propio', azar(2) > 0),
};
for (const [nombre, crea] of Object.entries(clases)) {
  let mal = 0, guardados = 0;
  for (let vez = 0; vez < 6; vez++) {
    const e = new Espejo(crea());
    for (const k of Object.getOwnPropertyNames(e.objeto)) if (k >= 0) e.nombres['k' + k] = e.objeto[k];
    // Con atributos propios no se vuelve: que no pase siempre. Los de un parámetro enlazado no los lleva bien V8.
    const posibles = Object.keys(pasos).filter((p) => p !== 'define' || (vez % 2 && nombre !== 'enlazados'));
    for (let paso = 0; paso < 12; paso++) { pasos[posibles[azar(posibles.length)]](e); mal += e.diferencias(); guardados += Object.keys(e.objeto).length; }
  }
  console.log(nombre, mal, guardados);
}

// Una enumeración de TypeScript: los nombres van doblando.
const Marca = {};
for (let i = 0; i < 31; i++) Marca[Marca['M' + i] = 1 << i] = 'M' + i;
console.log(Object.keys(Marca).length, Marca[1 << 30], Marca[1 << 24], Marca[3], Object.keys(Marca).slice(0, 4), Object.keys(Marca).slice(29, 33));

// Muy salteada y luego llena: todo lo que se hace con una lista corriente.
const lista = [];
lista[2000] = 'último';
for (let i = 0; i < 2000; i++) lista[i] = i;
console.log(lista.length, lista.indexOf(1999), lista.reduce((a, b) => a + (b > 0 ? b : 0), 0), lista.push('más'), lista.pop(), lista.shift(), lista.splice(1, 1990).length, lista);
// Cerrada mientras está salteada, y con algún elemento que no es un valor.
for (const cierra of [Object.freeze, Object.seal, Object.preventExtensions]) {
  const cerrada = [];
  cerrada[3000] = 1;
  for (let i = 0; i < 100; i++) cerrada[i] = i;
  cierra(cerrada);
  for (let i = 0; i < 1500; i++) cerrada[i] = -1;
  console.log(Object.keys(cerrada).length, cerrada[99], cerrada[100], cerrada.length, Object.getOwnPropertyDescriptor(cerrada, 5));
}
const conAcceso = { get 1500() { return 'leído'; } };
for (let i = 0; i < 1500; i++) conAcceso[i] = i;
console.log(conAcceso[1500], Object.keys(conAcceso).length, Object.getOwnPropertyDescriptor(conAcceso, 1500).set);
// Un prototipo que pasa de salteado a lleno asoma igual por los huecos.
const padre = []; padre[2500] = 'p';
const hijo = Object.setPrototypeOf([, 1], padre);
for (let i = 0; i < 2000; i++) padre[i] = 'p' + i;
console.log(hijo[0], hijo[1], hijo[1999], hijo[2000], hijo[2500], 2499 in hijo);
// Asignar donde hay una función, un valor que no se deja cambiar o un prototipo con algo que decir.
const dichos = [];
const especial = { 9000: 'a' };
Object.defineProperty(especial, 7000, { set(v) { dichos.push(v); }, configurable: true });
Object.defineProperty(especial, 8000, { value: 'fijo', configurable: true });
const heredero = Object.create(Object.defineProperty({}, 6000, { set(v) { dichos.push('padre ' + v); } }));
for (const i of [5000, 6000, 7000, 8000, 9000]) { especial[i] = i; heredero[i] = i; }
console.log(especial, Object.keys(heredero), dichos);
(() => { 'use strict'; try { especial[8000] = 1; } catch (e) { console.log(e.message); } try { Object.freeze([, 1])[0] = 1; } catch (e) { console.log(e.message); } })();
