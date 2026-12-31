// Lee los datos de ICU que tiene cargados este Node: los mismos con los que contesta su `Intl`.
//
//   node herramientas/intl-icu.mjs lista [prefijo]          nombres de los recursos
//   node herramientas/intl-icu.mjs ver es [ruta/dentro]     un recurso, en JSON
//
// ICU guarda todo en un paquete («CmnD»): un índice de nombres y, detrás, los recursos («ResB»), que son árboles de tablas,
// listas, textos y números. Aquí se leen los dos formatos, sin ICU de por medio. Lo usa `intl-datos.mjs`.
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

/** El paquete de datos: dentro de la biblioteca de ICU que ha cargado Node o, si va incluida, del propio Node. */
function buscarPaquete() {
  const cargadas = process.report.getReport().sharedObjects;
  const candidatas = [...cargadas.filter((r) => /icudata/.test(r)), ...cargadas.filter((r) => /node/.test(r)), process.execPath];
  for (const ruta of candidatas) {
    const datos = readFileSync(ruta);
    for (let en = datos.indexOf('CmnD'); en >= 0; en = datos.indexOf('CmnD', en + 4)) {
      // La marca «CmnD» está 12 bytes detrás del principio de la cabecera, que empieza por su tamaño y 0xda 0x27.
      const inicio = en - 12;
      if (inicio >= 0 && datos[inicio + 2] === 0xda && datos[inicio + 3] === 0x27) return { ruta, datos: datos.subarray(inicio) };
    }
  }
  throw new Error('no encuentro los datos de ICU de este Node');
}

/** Un recurso «ResB» ya localizado: cabecera, índices y las tres zonas donde viven claves, textos y árboles. */
class Recurso {
  constructor(datos, comun) {
    this.d = datos.subarray(datos.readUInt16LE(0));
    this.raiz = this.d.readUInt32LE(0);
    const indice = (i) => (i < n ? this.d.readInt32LE(4 + 4 * i) : 0);
    const n = this.d.readUInt32LE(4) & 0xff;
    const atributos = indice(5);
    this.sinHerencia = (atributos & 1) !== 0;
    this.esComun = (atributos & 2) !== 0;
    this.comun = atributos & 4 ? comun() : null;
    this.unidades = indice(1) * 4;
    this.inicioClaves = 4 + 4 * n;
    // Un recurso sin claves propias numera las del común desde cero.
    this.finClaves = this.unidades > this.inicioClaves ? this.unidades : 0;
    this.limiteComun = ((indice(0) >>> 8) & 0xffffff) | (((atributos >>> 12) & 0xf) << 24);
    this.limiteComun16 = atributos >>> 16;
  }
  terminado(en) { let f = en; while (this.d[f]) f++; return this.d.toString('latin1', en, f); }
  clave16(o) { return o < this.finClaves ? this.terminado(o) : this.comun.terminado(this.comun.inicioClaves + o - this.finClaves); }
  clave32(o) { return o >= 0 ? this.terminado(o) : this.comun.terminado(this.comun.inicioClaves + (o & 0x7fffffff)); }
  textoV2(o) {
    if (o < this.limiteComun) return this.comun.textoEn(o);
    return this.textoEn(o - this.limiteComun);
  }
  textoEn(o) {
    let p = this.unidades + 2 * o, largo;
    const primera = this.d.readUInt16LE(p);
    if (primera < 0xdc00 || primera > 0xdfff) { largo = 0; while (this.d.readUInt16LE(p + 2 * largo)) largo++; }
    else if (primera < 0xdfef) { largo = primera & 0x3ff; p += 2; }
    else if (primera < 0xdfff) { largo = ((primera - 0xdfef) << 16) | this.d.readUInt16LE(p + 2); p += 4; }
    else { largo = (this.d.readUInt16LE(p + 2) << 16) | this.d.readUInt16LE(p + 4); p += 6; }
    return this.d.toString('utf16le', p, p + 2 * largo);
  }
  de16(v) { return (6 << 28) | (v < this.limiteComun16 ? v : v - this.limiteComun16 + this.limiteComun); }
  /** Convierte un nodo en un valor de JavaScript. Los alias quedan como `{ alias: ruta }`. */
  valor(res = this.raiz) {
    const tipo = res >>> 28, o = res & 0x0fffffff, { d } = this;
    switch (tipo) {
      case 0: case 3: {
        if (o === 0) return '';
        const largo = d.readInt32LE(4 * o), texto = d.toString('utf16le', 4 * o + 4, 4 * o + 4 + 2 * largo);
        return tipo === 3 ? { alias: texto } : texto;
      }
      case 1: return o === 0 ? d.subarray(0, 0) : d.subarray(4 * o + 4, 4 * o + 4 + d.readInt32LE(4 * o));
      case 2: {
        const tabla = {};
        if (o === 0) return tabla;
        const n = d.readUInt16LE(4 * o), valores = 4 * o + 2 * (n + 1 + ((n + 1) & 1));
        for (let i = 0; i < n; i++) tabla[this.clave16(d.readUInt16LE(4 * o + 2 + 2 * i))] = this.valor(d.readUInt32LE(valores + 4 * i));
        return tabla;
      }
      case 4: {
        const tabla = {};
        if (o === 0) return tabla;
        const n = d.readInt32LE(4 * o);
        for (let i = 0; i < n; i++) tabla[this.clave32(d.readInt32LE(4 * o + 4 + 4 * i))] = this.valor(d.readUInt32LE(4 * o + 4 + 4 * n + 4 * i));
        return tabla;
      }
      case 5: {
        const tabla = {}, p = this.unidades + 2 * o, n = d.readUInt16LE(p);
        for (let i = 0; i < n; i++) tabla[this.clave16(d.readUInt16LE(p + 2 + 2 * i))] = this.valor(this.de16(d.readUInt16LE(p + 2 + 2 * n + 2 * i)) >>> 0);
        return tabla;
      }
      case 6: return this.textoV2(o);
      case 7: return (o << 4) >> 4;
      case 8: {
        if (o === 0) return [];
        const n = d.readInt32LE(4 * o);
        return Array.from({ length: n }, (_, i) => this.valor(d.readUInt32LE(4 * o + 4 + 4 * i)));
      }
      case 9: {
        const p = this.unidades + 2 * o, n = d.readUInt16LE(p);
        return Array.from({ length: n }, (_, i) => this.valor(this.de16(d.readUInt16LE(p + 2 + 2 * i)) >>> 0));
      }
      case 14: {
        const n = o === 0 ? 0 : d.readInt32LE(4 * o);
        return Array.from({ length: n }, (_, i) => d.readInt32LE(4 * o + 4 + 4 * i));
      }
      default: throw new Error(`tipo de recurso desconocido: ${tipo}`);
    }
  }
}

/** El paquete abierto. `leer('curr/es')` devuelve el árbol entero, o `undefined` si no existe. */
export class Icu {
  #entradas = new Map(); #recursos = new Map(); #valores = new Map();
  constructor() {
    const { ruta, datos } = buscarPaquete();
    this.ruta = ruta;
    const indice = datos.subarray(datos.readUInt16LE(0));
    const n = indice.readUInt32LE(0);
    for (let i = 0; i < n; i++) {
      const nombre = indice.readUInt32LE(4 + 8 * i), fin = indice.indexOf(0, nombre);
      const completo = indice.toString('latin1', nombre, fin);
      this.version ??= completo.split('/')[0];
      this.#entradas.set(completo.replace(/^[^/]*\//, ''), indice.subarray(indice.readUInt32LE(8 + 8 * i)));
    }
  }
  nombres() { return [...this.#entradas.keys()]; }
  #abrir(nombre) {
    if (!this.#recursos.has(nombre)) {
      const datos = this.#entradas.get(`${nombre}.res`);
      const comun = () => this.#abrir(nombre.includes('/') ? `${nombre.slice(0, nombre.lastIndexOf('/'))}/pool` : 'pool');
      this.#recursos.set(nombre, datos && new Recurso(datos, comun));
    }
    return this.#recursos.get(nombre);
  }
  leer(nombre) {
    if (!this.#valores.has(nombre)) this.#valores.set(nombre, this.#abrir(nombre)?.valor());
    return this.#valores.get(nombre);
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [, , orden, nombre = '', ruta = ''] = process.argv, icu = new Icu();
  if (orden === 'lista') console.log(icu.nombres().filter((x) => x.startsWith(nombre)).join('\n'));
  else if (orden === 'ver') console.log(JSON.stringify(ruta.split('/').filter(Boolean).reduce((v, k) => v?.[k], icu.leer(nombre)), null, 1));
  else { console.error('uso: node herramientas/intl-icu.mjs {lista [prefijo] | ver recurso [ruta]}'); process.exit(2); }
}
