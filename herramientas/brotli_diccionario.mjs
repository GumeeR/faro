#!/usr/bin/env node
// Saca de Node el diccionario estático de Brotli (RFC 7932, apéndice A) y los sufijos y prefijos de sus transformaciones.
//
//   node herramientas/brotli_diccionario.mjs                    escribe crates/compress/src/brotli/dictionary.bin
//   node herramientas/brotli_diccionario.mjs transformaciones   enseña qué hace cada transformación con una palabra
//   node herramientas/brotli_diccionario.mjs contextos          enseña el contexto de cada pareja de bytes, para contrastar las tablas
//
// Node lleva el diccionario dentro de su descompresor. Se fabrican flujos cuyas copias apuntan más allá de lo ya escrito, que es como Brotli
// nombra una palabra, y se recoge lo que devuelve.
import { writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { crc32, brotliDecompressSync } from 'node:zlib';
import { Bits, codigoPlano, codigoUnico, cuantos, distancia, orden, ultimoMetabloque } from './brotli_flujos.mjs';

export const BITS = [0, 0, 0, 0, 10, 10, 11, 11, 10, 10, 10, 10, 10, 9, 9, 8, 7, 7, 8, 7, 7, 6, 6, 5, 5];

/** Un flujo con una copia de longitud `largo` por cada identificador de palabra. `salida` es lo que ocupa cada una ya transformada. */
function flujo(largo, ids, salida) {
  const b = new Bits();
  b.put(0, 1); // ventana de 64 KiB
  ultimoMetabloque(b, ids.length * salida);
  cuantos(b, 1); cuantos(b, 1); cuantos(b, 1);
  b.put(0, 6); // NPOSTFIX y NDIRECT
  b.put(0, 2); cuantos(b, 1); cuantos(b, 1);
  codigoUnico(b, 0, 256);
  const o = orden(0, largo);
  codigoUnico(b, o.simbolo, 704);
  const distancias = codigoPlano(b, 6);
  let escrito = 0;
  for (const id of ids) {
    o.extra(b);
    const d = distancia(Math.min(escrito, 65536 - 16) + 1 + id);
    distancias(d.simbolo); d.extra(b);
    escrito += salida;
  }
  return b.fin();
}

/** Transforma una palabra sin saber cuánto ocupa el resultado: prueba tamaños hasta que el flujo cuadra. */
export function transformar(largo, id) {
  for (let salida = 1; salida <= 48; salida++) {
    try { return brotliDecompressSync(flujo(largo, [id], salida)); } catch { /* no era ese tamaño */ }
  }
  return null;
}

/** El contexto (0 a 63) que da el modo `modo` cuando los dos bytes anteriores son `p2` y `p1`. */
export function contexto(modo, p2, p1) {
  const b = new Bits();
  b.put(0, 1);
  ultimoMetabloque(b, 3);
  // Dos tipos de bloque de literales: el primero dura dos bytes; el segundo tiene un árbol por contexto, que escribe su número.
  cuantos(b, 2); codigoUnico(b, 1, 4); codigoUnico(b, 0, 26); b.put(1, 2);
  cuantos(b, 1); cuantos(b, 1); b.put(0, 6);
  b.put(0, 2).put(modo, 2);
  cuantos(b, 65); b.put(0, 1); // sin ceros repetidos
  const mapa = codigoDe65(b);
  for (let i = 0; i < 64; i++) mapa(64);
  for (let i = 0; i < 64; i++) mapa(i);
  b.put(0, 1); cuantos(b, 1);
  for (let i = 0; i < 64; i++) codigoUnico(b, i, 256);
  const plano = codigoPlano(b, 8);
  const o = orden(3, 2);
  codigoUnico(b, o.simbolo, 704); codigoUnico(b, 0, 64);
  o.extra(b); plano(p2); plano(p1); b.put(0, 2);
  return brotliDecompressSync(b.fin())[2];
}
/** Alfabeto de 65 símbolos: los 63 primeros de 6 bits y los dos últimos de 7. */
function codigoDe65(b) {
  b.put(0, 2);
  // Con dos códigos de un bit el espacio queda lleno y ya no se lee ninguno más.
  for (const l of [1, 2, 3, 4, 0, 5, 17, 6, 16, 7]) l === 6 || l === 7 ? b.put(7, 4) : b.put(0, 2); // «1» se escribe 0111
  for (let i = 0; i < 65; i++) b.put(i < 63 ? 0 : 1, 1);
  const inv = (v, n) => { let r = 0; for (let i = 0; i < n; i++) r |= ((v >> i) & 1) << (n - 1 - i); return r; };
  return (s) => (s < 63 ? b.put(inv(s, 6), 6) : b.put(inv(126 + s - 63, 7), 7));
}

if (process.argv[1] === fileURLToPath(import.meta.url)) principal(process.argv[2]);

function principal(que) {
  if (que === 'contextos') {
    for (let modo = 0; modo < 4; modo++) {
      const fila = (f) => Array.from({ length: 256 }, (_, i) => f(i)).join(',');
      console.log(`modo ${modo}\n p1 ${fila((i) => contexto(modo, 0, i))}\n p2 ${fila((i) => contexto(modo, i, 0))}`);
    }
  } else if (que === 'transformaciones') {
    for (let t = 0; t < 122; t++) console.log(t, JSON.stringify(transformar(12, t << BITS[12])?.toString('latin1')), JSON.stringify(transformar(4, (t << BITS[4]) + 1000)?.toString('latin1')));
  } else {
    const trozos = [];
    for (let largo = 4; largo <= 24; largo++) {
      const n = 1 << BITS[largo];
      trozos.push(brotliDecompressSync(flujo(largo, Array.from({ length: n }, (_, i) => i), largo)));
    }
    const todo = Buffer.concat(trozos);
    // Contrastado con la tabla de libbrotlicommon, que contiene estos mismos bytes seguidos.
    if (todo.length !== 122784 || crc32(todo) !== 0x5136cb04) throw new Error(`diccionario inesperado: ${todo.length} bytes, CRC ${crc32(todo).toString(16)}`);
    writeFileSync(new URL('../crates/compress/src/brotli/dictionary.bin', import.meta.url), todo);
    console.log('dictionary.bin: 122784 bytes, CRC-32 5136cb04');
  }
}
