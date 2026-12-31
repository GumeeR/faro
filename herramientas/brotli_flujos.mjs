// Piezas para escribir a mano flujos de Brotli (RFC 7932). Las usan los guiones que sacan el diccionario y las tablas de contexto de Node y
// el que fabrica flujos al azar para las pruebas.

/** Escribe bits empezando por el menos significativo, como manda la norma. */
export class Bits {
  bytes = []; #acc = 0n; #n = 0n;
  put(valor, n) {
    this.#acc |= BigInt(valor) << this.#n; this.#n += BigInt(n);
    while (this.#n >= 8n) { this.bytes.push(Number(this.#acc & 255n)); this.#acc >>= 8n; this.#n -= 8n; }
    return this;
  }
  alinear() { if (this.#n > 0n) this.put(0, 8 - Number(this.#n)); return this; }
  /** Los bits que aún no llenan un byte, y cuántos son. */
  resto() { return [this.#acc, this.#n]; }
  fin() { this.alinear(); return Buffer.from(this.bytes); }
}

/** Bits con que se escribe un símbolo suelto en un código simple. */
export const bitsDeAlfabeto = (n) => 32 - Math.clz32(n - 1);

/** Código de un solo símbolo: después cuesta cero bits. */
export function codigoUnico(b, simbolo, alfabeto) { b.put(1, 2).put(0, 2).put(simbolo, bitsDeAlfabeto(alfabeto)); }

/** Código de 2^longitud símbolos seguidos desde el 0, todos de la misma longitud. Devuelve cómo escribir cada uno. */
export function codigoPlano(b, longitud) {
  // Un único código de longitudes con valor cuesta cero bits por símbolo, así que basta con declararlo.
  const ORDEN = [1, 2, 3, 4, 0, 5, 17, 6, 16, 7, 8, 9, 10, 11, 12, 13, 14, 15];
  b.put(0, 2);
  for (const l of ORDEN) l === longitud ? b.put(2, 2) : b.put(0, 2); // «3» se escribe 10; «0», 00
  return (s) => { let r = 0; for (let i = 0; i < longitud; i++) r |= ((s >> i) & 1) << (longitud - 1 - i); b.put(r, longitud); };
}

/** Número de tipos de bloque o de árboles, de 1 a 256. */
export function cuantos(b, n) {
  if (n === 1) { b.put(0, 1); return; }
  const k = 31 - Math.clz32(n - 1);
  b.put(1, 1).put(k, 3).put(n - 1 - (1 << k), k);
}

/** Cabecera del último metabloque, de `largo` bytes. */
export function ultimoMetabloque(b, largo) {
  b.put(1, 1).put(0, 1);
  const v = largo - 1, n = v < 1 << 16 ? 4 : v < 1 << 20 ? 5 : 6;
  b.put(n - 4, 2).put(v, n * 4);
}

const INSERTAR = [0, 1, 2, 3, 4, 5, 6, 8, 10, 14, 18, 26, 34, 50, 66, 98, 130, 194, 322, 578, 1090, 2114, 6210, 22594];
const INSERTAR_BITS = [0, 0, 0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 7, 8, 9, 10, 12, 14, 24];
const COPIAR = [2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 14, 18, 22, 30, 38, 54, 70, 102, 134, 198, 326, 582, 1094, 2118];
const COPIAR_BITS = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 7, 8, 9, 10, 24];
const CELDA = [[128, 192, 384], [256, 320, 512], [448, 576, 640]];

/** Símbolo y bits extra de «inserta `i` literales y copia `c` bytes», con distancia explícita. */
export function orden(i, c) {
  const ki = INSERTAR.findLastIndex((x) => x <= i), kc = COPIAR.findLastIndex((x) => x <= c);
  return { simbolo: CELDA[ki >> 3][kc >> 3] + ((ki & 7) << 3) + (kc & 7),
    extra: (b) => b.put(i - INSERTAR[ki], INSERTAR_BITS[ki]).put(c - COPIAR[kc], COPIAR_BITS[kc]) };
}

/** Código de distancia y bits extra con NPOSTFIX = NDIRECT = 0. */
export function distancia(d) {
  const v = d + 3, n = 30 - Math.clz32(v); // v = (2 + h) << n | extra
  return { simbolo: 16 + 2 * (n - 1) + ((v >> n) & 1), extra: (b) => b.put(v & ((1 << n) - 1), n) };
}
