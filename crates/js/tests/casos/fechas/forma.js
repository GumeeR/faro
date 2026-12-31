// Qué propiedades tiene `Date`, con sus atributos.
const describir = (objeto, nombre) => {
  for (const clave of Reflect.ownKeys(objeto)) {
    if (clave === 'toTemporalInstant') continue; // `Temporal` no está.
    const p = Object.getOwnPropertyDescriptor(objeto, clave), f = p.value;
    const forma = [p.writable, p.enumerable, p.configurable].map((x) => (x ? 1 : 0)).join('');
    console.log(`${nombre}[${String(clave)}]`, forma, typeof f, typeof f === 'function' ? `${f.name}/${f.length}` : '');
  }
};
describir(Date, 'Date');
describir(Date.prototype, 'Date.prototype');
console.log(Date.prototype.toGMTString === Date.prototype.toUTCString, Object.getPrototypeOf(Date.prototype) === Object.prototype);
console.log(Object.getOwnPropertyDescriptor(globalThis, 'Date').enumerable, Object.prototype.toString.call(new Date()), Object.prototype.toString.call(Date.prototype));

const llamar = (f) => { try { return f(); } catch (e) { return String(e); } };
for (const clave of Reflect.ownKeys(Date.prototype)) {
  if (clave === 'constructor' || clave === 'toJSON' || clave === 'toTemporalInstant') continue;
  for (const receptor of [undefined, 1, 'texto', {}, [], Date.prototype, new Proxy(new Date(0), {})])
    console.log(String(clave), typeof receptor, llamar(() => Date.prototype[clave].call(receptor, 'number')));
}

// Lo que no depende de qué hora sea.
const antes = Date.now(), ahora = new Date(), despues = Date.now();
console.log(Number.isInteger(antes), antes <= +ahora && +ahora <= despues, antes > 1.7e12, typeof Date(), typeof Date(2020, 1), Date(5).length > 30);
