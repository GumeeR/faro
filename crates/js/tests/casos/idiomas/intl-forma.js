// Qué hay en `Intl`: nombres, orden, atributos, prototipos y etiquetas.
const mostrar = (objeto) => Reflect.ownKeys(objeto).map((clave) => {
  const d = Object.getOwnPropertyDescriptor(objeto, clave);
  const rasgos = (d.writable ? 'w' : '-') + (d.enumerable ? 'e' : '-') + (d.configurable ? 'c' : '-');
  const f = d.value ?? d.get;
  const que = typeof f === 'function' ? `${d.get ? 'get ' : ''}${f.name}(${f.length})${f.hasOwnProperty('prototype') ? ' clase' : ''}` : typeof f === 'string' || typeof f === 'number' ? f : typeof f;
  return `${String(clave)} ${rasgos} ${que}`;
}).join('\n  ');
console.log('Intl\n ', mostrar(Intl));
console.log(Object.getOwnPropertyDescriptor(globalThis, 'Intl').enumerable, String(Intl), typeof Intl, Object.getPrototypeOf(Intl) === Object.prototype);
for (const nombre of Object.getOwnPropertyNames(Intl).filter((n) => Intl[n].prototype)) {
  const clase = Intl[nombre];
  console.log(nombre + '\n ', mostrar(clase));
  console.log(nombre + '.prototype\n ', mostrar(clase.prototype));
  console.log(Object.getPrototypeOf(clase) === Function.prototype, Object.getPrototypeOf(clase.prototype) === Object.prototype);
}
const trozos = new Intl.Segmenter('es').segment('hola');
const recorrido = trozos[Symbol.iterator]();
console.log(mostrar(Object.getPrototypeOf(trozos)), trozos.constructor === Object, String(trozos));
console.log(mostrar(Object.getPrototypeOf(recorrido)), String(recorrido));
console.log(Object.getPrototypeOf(Object.getPrototypeOf(recorrido)) === Object.getPrototypeOf(Object.getPrototypeOf([][Symbol.iterator]())), recorrido[Symbol.iterator]() === recorrido);

// Con `new`, sin `new` y con clases que heredan.
const argumentos = { DisplayNames: ['es', { type: 'region' }], Locale: ['es'] };
for (const nombre of Object.getOwnPropertyNames(Intl).filter((n) => Intl[n].prototype)) {
  const args = argumentos[nombre] ?? ['es'];
  const objeto = new Intl[nombre](...args);
  console.log(nombre, String(objeto), Object.keys(objeto).length, objeto instanceof Intl[nombre], Object.prototype.toString.call(Intl[nombre].prototype));
  class Hija extends Intl[nombre] {}
  const hija = new Hija(...args);
  console.log(hija instanceof Hija, Object.getPrototypeOf(hija) === Hija.prototype);
  try { console.log(Intl[nombre](...args) instanceof Intl[nombre]); } catch (e) { console.log(String(e)); }
  const ajeno = Reflect.construct(Intl[nombre], args, Array);
  console.log(Array.isArray(ajeno), Object.getPrototypeOf(ajeno) === Array.prototype);
}

// A la antigua: el servicio se guarda en el objeto que hereda.
for (const nombre of ['NumberFormat', 'DateTimeFormat']) {
  const Clase = Intl[nombre];
  const viejo = Object.create(Clase.prototype);
  console.log(Clase.call(viejo, 'es') === viejo);
  const [simbolo] = Object.getOwnPropertySymbols(viejo);
  const d = Object.getOwnPropertyDescriptor(viejo, simbolo);
  console.log(String(simbolo), d.writable, d.enumerable, d.configurable, d.value instanceof Clase);
  console.log(viejo.resolvedOptions().locale, viejo.format(0).length > 0, viejo.format === viejo.format);
  for (const f of [() => viejo.formatToParts(0), () => Clase.call(viejo, 'es'), () => Object.create(Clase.prototype).format, () => Object.create(Clase.prototype).resolvedOptions(), () => Clase.prototype.format, () => Clase.prototype.resolvedOptions.call(1)]) {
    try { console.log(typeof f()); } catch (e) { console.log(String(e)); }
  }
  console.log(Clase.call({}, 'es') instanceof Clase, Clase.call(undefined, 'es') instanceof Clase);
}
