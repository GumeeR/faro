#!/usr/bin/env node
// Casos de descompresión con el veredicto de zlib y Brotli de Node.
//
//   node herramientas/compress_casos.mjs     escribe crates/compress/tests/datos/casos.bin
//
// Cada caso son 13 bytes de cabecera y los datos comprimidos: formato (0 DEFLATE, 1 zlib, 2 gzip, 3 Brotli), cuánto ocupan, cuánto ocupa la
// salida (0xffffffff si Node los rechaza) y el CRC-32 de la salida. Los números van en little-endian.
import { writeFileSync } from 'node:fs';
import * as z from 'node:zlib';
import { azar, flujo } from './brotli_azar.mjs';
import { contexto } from './brotli_diccionario.mjs';

const LEER = [z.inflateRawSync, z.inflateSync, z.gunzipSync, z.brotliDecompressSync];
const casos = [], cuenta = { bien: 0, mal: 0 };
function caso(formato, datos) {
  let salida = null;
  try { salida = LEER[formato](datos, { maxOutputLength: 1 << 24 }); } catch { /* veredicto: no vale */ }
  salida ? cuenta.bien++ : cuenta.mal++;
  const c = Buffer.alloc(13);
  c[0] = formato; c.writeUInt32LE(datos.length, 1); c.writeUInt32LE(salida ? salida.length : 0xffffffff, 5); c.writeUInt32LE(salida ? z.crc32(salida) : 0, 9);
  casos.push(c, datos);
}

// ------------------------------------------------------------------ entradas
const r = azar(20);
const PALABRAS = 'the of and que de la window document function return width: height: http://www. <div class="caja"> </span> navegador página está ñandú 水 0px; {color:#fff} true, null'.split(' ');
const texto = (n) => { let t = ''; while (t.length < n) t += PALABRAS[Math.floor(r() ** 2 * PALABRAS.length)] + (r() < 0.1 ? '\n' : ' '); return Buffer.from(t).subarray(0, n); };
const ruido = (n) => Buffer.from(Array.from({ length: n }, () => r.hasta(256)));
const filas = (n) => Buffer.from(Array.from({ length: n }, (_, i) => (i % 97) + ((i / 97) | 0) * 3 + r.hasta(2)));
const ceros = (n) => Buffer.alloc(n, 7);
const mezcla = (n) => Buffer.concat([texto(n >> 2), ruido(Math.min(n >> 3, 600)), ceros(n >> 2), filas(n >> 2)]);

const pequenas = [Buffer.alloc(0), Buffer.from('a'), Buffer.from('ab'), Buffer.from('abcabcabcabc'), texto(60), texto(700), ruido(300), filas(1500), ceros(5000), mezcla(3000)];
for (const e of pequenas) for (const level of [0, 1, 3, 6, 9]) { caso(0, z.deflateRawSync(e, { level })); if (level !== 3) caso(1, z.deflateSync(e, { level })); if (level === 6) caso(2, z.gzipSync(e, { level })); }
for (const e of [texto(20000), mezcla(40000), filas(9000)]) for (const strategy of [1, 2, 3, 4]) caso(0, z.deflateRawSync(e, { strategy }));
for (let windowBits = 9; windowBits <= 15; windowBits++) caso(1, z.deflateSync(texto(9000), { windowBits, memLevel: windowBits - 6 }));
for (const level of [1, 6, 9]) { caso(2, z.gzipSync(texto(70000), { level })); caso(0, z.deflateRawSync(ceros(300000), { level })); }
for (const e of pequenas) for (const q of [0, 2, 5, 9, 11]) caso(3, z.brotliCompressSync(e, { params: { [z.constants.BROTLI_PARAM_QUALITY]: q } }));
for (let q = 0; q <= 11; q++) for (const mode of [0, 1, 2]) caso(3, z.brotliCompressSync(mode === 2 ? filas(6000) : texto(6000), { params: { [z.constants.BROTLI_PARAM_QUALITY]: q, [z.constants.BROTLI_PARAM_MODE]: mode, [z.constants.BROTLI_PARAM_LGWIN]: 10 + q } }));
for (const q of [1, 5, 11]) { caso(3, z.brotliCompressSync(texto(90000), { params: { [z.constants.BROTLI_PARAM_QUALITY]: q } })); caso(3, z.brotliCompressSync(ceros(3000000), { params: { [z.constants.BROTLI_PARAM_QUALITY]: q } })); }

// ------------------------------------------------------------------ gzip con cabeceras opcionales y varios miembros
const miembro = z.gzipSync(texto(200)), cuerpo = miembro.subarray(10);
const cabecera = (marcas, extra) => { const h = Buffer.concat([Buffer.from([0x1f, 0x8b, 8, marcas, 1, 2, 3, 4, 0, 3]), extra]);
  if (!(marcas & 2)) return h; const c = Buffer.alloc(2); c.writeUInt16LE(z.crc32(h) & 0xffff); return Buffer.concat([h, c]); };
const EXTRA = Buffer.from([5, 0, 1, 2, 0, 4, 5]), NOMBRE = Buffer.from('página.html\0', 'latin1'), COMENTARIO = Buffer.from('un comentario\0');
for (let m = 0; m < 32; m++) caso(2, Buffer.concat([cabecera(m, Buffer.concat([m & 4 ? EXTRA : ceros(0), m & 8 ? NOMBRE : ceros(0), m & 16 ? COMENTARIO : ceros(0)])), cuerpo]));
for (const cola of [miembro, Buffer.concat([miembro, z.gzipSync(''), miembro]), Buffer.alloc(9), Buffer.from('basura'), Buffer.from([0x1f, 0x8b, 9]), miembro.subarray(0, 50)]) caso(2, Buffer.concat([miembro, cola]));

// ------------------------------------------------------------------ Brotli retorcido
const vistos = new Map(), lento = (m, p1, p2) => { const k = m << 16 | p1 << 8 | p2; if (!vistos.has(k)) vistos.set(k, contexto(m, p2, p1)); return vistos.get(k); };
const raros = [];
for (let s = 1; raros.length < 150; s++) { const f = flujo(s, lento); if (f && f.length < 1400) raros.push(f); }
raros.forEach((f) => caso(3, f));

// ------------------------------------------------------------------ dañados: un bit o un byte cambiado, o unos cuantos quitados
const base = [z.deflateRawSync(texto(300)), z.deflateRawSync(texto(1500), { level: 9 }), z.deflateRawSync(filas(700)), z.deflateRawSync(texto(100), { strategy: 4 })];
const danar = (d) => { const c = Buffer.from(d), i = r.hasta(r() < 0.5 ? Math.min(c.length, 60) : c.length); if (r() < 0.6) c[i] ^= 1 << r.hasta(8); else if (r() < 0.5) c[i] = r.hasta(256); else return Buffer.concat([c.subarray(0, i), c.subarray(i + 1 + r.hasta(3))]); return c; };
for (let i = 0; i < 240; i++) caso(0, danar(base[i % base.length]));
for (let i = 0; i < 40; i++) { caso(1, danar(z.deflateSync(texto(80)))); caso(2, danar(miembro)); }
const cortos = raros.filter((f) => f.length < 500).concat([z.brotliCompressSync(texto(300)), z.brotliCompressSync(texto(900))]);
for (let i = 0; i < 400; i++) caso(3, danar(cortos[i % cortos.length]));

const todo = Buffer.concat(casos);
writeFileSync(new URL('../crates/compress/tests/datos/casos.bin', import.meta.url), todo);
console.log(`${casos.length / 2} casos (${cuenta.bien} válidos, ${cuenta.mal} que Node rechaza), ${todo.length} bytes`);
