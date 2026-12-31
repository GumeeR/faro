#!/usr/bin/env node
// Banco de imágenes de `faro-image`, con lo que decodifica Chromium de cada una.
//
//   node herramientas/image_casos.mjs [carpeta]     escribe crates/image/tests/datos/casos.bin (y las imágenes sueltas en la carpeta)
//
// Formato de casos.bin, con los números en little-endian: por cada caso, longitud (u16) y nombre; longitud (u32) y archivo; longitud (u32) y un JSON
// con lo esperado; y longitud (u32) y píxeles esperados, comprimidos con zlib. Los píxeles van solo donde se admite una diferencia
// (`tolerancia`); en los demás, el JSON lleva su CRC-32. Siempre son RGBA premultiplicado, que es como los guarda Chromium.
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { crc32, deflateSync } from 'node:zlib';
import { azar } from './brotli_azar.mjs';
import { decodificar } from './image_chromium.mjs';
import * as E from './image_escribir.mjs';

const r = azar(7), casos = [];
/** `modo`: 'todo' (ImageDecoder, con animación) o 'lienzo' (lo que se ve en una página: JPEG, WebP con pérdidas y archivos rotos). */
const caso = (nombre, datos, modo = 'todo', tolerancia = 0) => casos.push({ nombre, datos: Buffer.from(datos), modo, tolerancia });

// ------------------------------------------------------------------ dibujos
const onda = (x, y, c) => Math.round(127.5 + 127.5 * Math.sin((x * (c + 2)) / 7 + (y * (4 - c)) / 9 + c));
const opaco = (x, y, c) => (c === 3 ? 255 : onda(x, y, c));
const velado = (x, y, c) => (c === 3 ? [255, 0, 128, 40, 230][(x + 2 * y) % 5] : onda(x, y, c));
const liso = (...v) => (x, y, c) => v[c];
const escala = (bits) => (x, y, c) => (bits === 16 ? onda(x, y, c) * 257 + ((x * 7 + y) % 90) - (onda(x, y, c) === 255 ? 89 : 0) : onda(x, y, c) >> (8 - bits)) & (2 ** bits - 1);

// ------------------------------------------------------------------ PNG
const COLORES = Array.from({ length: 256 }, (_, i) => [(i * 37) & 255, (i * 91 + 20) & 255, 255 - i]);
const PLTE = (n) => E.trozo('PLTE', COLORES.slice(0, n).flat());
for (const [color, profundidades] of [[0, [1, 2, 4, 8, 16]], [2, [8, 16]], [3, [1, 2, 4, 8]], [4, [8, 16]], [6, [8, 16]]]) for (const bits of profundidades) for (const entrelazado of [false, true]) for (const [ancho, alto] of [[33, 13], [entrelazado ? 3 : 1, 2]]) {
  // El filtro de los formatos de menos de un byte también se prueba, aunque nadie lo use.
  const o = { ancho, alto, color, bits, entrelazado, muestra: escala(bits), filtro: () => r.hasta(5), antes: color === 3 ? [PLTE(2 ** bits)] : [] };
  const nombre = `color${color}-${bits}${entrelazado ? '-entrelazado' : ''}-${ancho}x${alto}`;
  caso(`${nombre}.png`, E.png(o));
  if (ancho < 9) continue;
  if (color === 0) caso(`${nombre}-trns.png`, E.png({ ...o, antes: [E.trozo('tRNS', E.b16(escala(bits)(4, 4, 0)))] }));
  if (color === 2) caso(`${nombre}-trns.png`, E.png({ ...o, antes: [E.trozo('tRNS', [0, 1, 2].flatMap((c) => E.b16(escala(bits)(4, 4, c))))] }));
  if (color === 3) caso(`${nombre}-trns.png`, E.png({ ...o, antes: [PLTE(2 ** bits), E.trozo('tRNS', [0, 128, 200].slice(0, bits === 1 ? 1 : 3))] }));
}
for (const n of [1, 2, 3, 4, 5, 6, 7, 8, 9]) caso(`entrelazado-${n}x${10 - n}.png`, E.png({ ancho: n, alto: 10 - n, color: 6, bits: 8, entrelazado: true, muestra: velado, filtro: (y) => y % 5 }));
const normal = { ancho: 20, alto: 14, color: 6, bits: 8, muestra: velado, filtro: (y) => y % 5 }, color = { ...normal, color: 2, muestra: opaco };
caso('idat-de-un-byte.png', E.png({ ...normal, ancho: 6, alto: 5, corte: 1 }));
caso('idat-vacio.png', E.png({ ...normal, antes: [E.trozo('IDAT', [])] }));
caso('paleta-corta.png', E.png({ ...normal, color: 3, muestra: (x) => x, antes: [PLTE(5)] }));
caso('auxiliar-danado.png', E.png({ ...color, antes: [E.trozo('gAMA', E.b32(45455), 1), E.trozo('tEXt', [65, 0, 66], 2)] }));
caso('basura-detras.png', Buffer.concat([E.png(normal), Buffer.from('basura')]));
caso('trns-en-rgba.png', E.png({ ...normal, antes: [E.trozo('tRNS', [0, 1])] }));
// Color: perfiles ICC y los trozos de PNG.
const PERFILES = { p3: [E.P3, [2.4, 1 / 1.055, 0.055 / 1.055, 1 / 12.92, 0.04045]], adobe: [E.ADOBE_RGB, 2.19921875], srgb: [E.SRGB, [2.4, 1 / 1.055, 0.055 / 1.055, 1 / 12.92, 0.04045]], tabla: [E.P3, Array.from({ length: 64 }, (_, i) => Math.round(65535 * (i / 63) ** 1.8))], gris: [null, 1.5] };
const perfil = (n) => E.icc(...PERFILES[n]), iccp = (p) => E.trozo('iCCP', [...Buffer.from('p\0\0'), ...deflateSync(p)]);
const cHRM = (...v) => E.trozo('cHRM', v.flatMap((x) => E.b32(Math.round(x * 1e5)))), SRGB = [0.3127, 0.329, 0.64, 0.33, 0.3, 0.6, 0.15, 0.06], ANCHO = [0.3127, 0.329, 0.708, 0.292, 0.17, 0.797, 0.131, 0.046];
for (const [n, antes] of Object.entries({ 'p3': [iccp(perfil('p3'))], 'adobe-rgb': [iccp(perfil('adobe'))], 'srgb-icc': [iccp(perfil('srgb'))], 'curva-en-tabla': [iccp(perfil('tabla'))],
  'gama-sola': [E.trozo('gAMA', E.b32(100000))], 'gama-y-primarios': [E.trozo('gAMA', E.b32(55556)), cHRM(...ANCHO)], 'gama-y-srgb': [E.trozo('gAMA', E.b32(100000)), cHRM(...SRGB)], 'srgb-manda': [E.trozo('sRGB', [0]), E.trozo('gAMA', E.b32(100000)), cHRM(...ANCHO)],
  'cicp-p3': [E.trozo('cICP', [12, 13, 0, 1])], 'cicp-2020': [E.trozo('cICP', [9, 1, 0, 1])], 'icc-roto': [iccp(Buffer.alloc(300, 7))], 'icc-de-grises-en-color': [iccp(perfil('gris'))] })) caso(`perfil-${n}.png`, E.png({ ...color, antes }), 'lienzo', 2);
caso('perfil-gris.png', E.png({ ...color, color: 0, antes: [iccp(perfil('gris'))] }), 'lienzo', 2);
for (const n of [3, 6]) caso(`exif-${n}.png`, E.png({ ...color, antes: [E.trozo('eXIf', E.tiff(n, true))] }), 'lienzo');
caso('anim-exif-6.png', E.apng({ ancho: 24, alto: 16, antes: [E.trozo('eXIf', E.tiff(6, true))], fotogramas: [{ x: 0, y: 0, ancho: 24, alto: 16, muestra: opaco }, { x: 0, y: 0, ancho: 9, alto: 9, muestra: opaco }] }), 'lienzo');
// Rotos.
const entero = E.png({ ...color, ancho: 40, alto: 40, filtro: () => 4 }), filas = E.filasPng({ ...color, ancho: 40, alto: 40, filtro: (y) => (y === 20 ? 9 : 1) });
caso('filtro-desconocido.png', E.png({ ...color, ancho: 40, alto: 40, comprimido: deflateSync(filas) }), 'lienzo');
for (const t of [0.3, 0.6, 0.95]) { caso(`cortado-${t}.png`, entero.subarray(0, Math.floor(entero.length * t)), 'lienzo'); }
const entre = E.png({ ...color, ancho: 40, alto: 40, entrelazado: true, filtro: () => 0 });
for (const t of [0.2, 0.5, 0.9]) caso(`cortado-entrelazado-${t}.png`, entre.subarray(0, Math.floor(entre.length * t)), 'lienzo');
const danado = Buffer.from(entero); danado[danado.length >> 1] ^= 0x10; caso('danado-por-la-mitad.png', danado, 'lienzo');
caso('sin-iend.png', entero.subarray(0, entero.length - 12), 'lienzo');
caso('crc-de-idat-mal.png', (() => { const d = Buffer.from(entero); d[d.length - 14] ^= 1; return d; })(), 'lienzo');

// ------------------------------------------------------------------ APNG
const todoEl = { x: 0, y: 0, ancho: 24, alto: 16 }, esquina = { x: 5, y: 3, ancho: 11, alto: 9 };
for (const retirar of [0, 1, 2]) for (const mezclar of [0, 1]) caso(`anim-retirar${retirar}-mezclar${mezclar}.png`, E.apng({ ancho: 24, alto: 16, vueltas: retirar, fotogramas: [{ ...todoEl, muestra: velado, retirar }, { ...esquina, muestra: velado, retirar, mezclar, num: 0 }, { ...esquina, x: 12, y: 6, muestra: liso(200, 10, 30, 128), mezclar, den: 0, num: 7 }, { x: 0, y: 0, ancho: 3, alto: 3, muestra: opaco, mezclar }] }), 'todo', 1);
caso('anim-oculta.png', E.apng({ ancho: 24, alto: 16, oculta: liso(255, 0, 0, 255), fotogramas: [{ ...todoEl, muestra: opaco, num: 33, den: 1000 }, { ...esquina, muestra: liso(0, 0, 255, 255) }] }));
caso('anim-de-uno.png', E.apng({ ancho: 24, alto: 16, fotogramas: [{ ...todoEl, muestra: opaco }] }));
caso('anim-primero-pequeno.png', E.apng({ ancho: 24, alto: 16, oculta: opaco, fotogramas: [{ ...esquina, muestra: velado, retirar: 2 }, { x: 0, y: 0, ancho: 4, alto: 4, muestra: opaco }] }), 'todo', 1);

// ------------------------------------------------------------------ GIF
const PAL = [[0, 0, 0], [255, 0, 0], [0, 200, 0], [0, 0, 255], [250, 240, 10], [255, 255, 255], [90, 90, 90], [10, 200, 220]], ajedrez = (n) => (x, y) => (x * 3 + y * 5 + ((x * y) >> 2)) % n;
const G = { ancho: 24, alto: 18, paleta: PAL }, F = { ancho: 24, alto: 18, indice: ajedrez(8) }, chico = { x: 6, y: 4, ancho: 12, alto: 9, indice: ajedrez(5), transparente: 2 };
caso('fijo.gif', E.gif({ ...G, fotogramas: [F] }));
caso('entrelazado.gif', E.gif({ ...G, fotogramas: [{ ...F, entrelazado: true }] }));
caso('transparente.gif', E.gif({ ...G, fotogramas: [{ ...F, transparente: 3 }] }));
caso('sin-control.gif', E.gif({ ...G, fotogramas: [{ ...F, control: false }] }));
caso('paleta-local.gif', E.gif({ ...G, fotogramas: [{ ...F, paleta: PAL.slice().reverse() }] }));
caso('sin-paleta.gif', E.gif({ ...G, paleta: undefined, fotogramas: [F] }));
caso('dos-colores.gif', E.gif({ ...G, paleta: PAL.slice(0, 2), fotogramas: [{ ...F, indice: ajedrez(2) }] }));
caso('256-colores.gif', E.gif({ ancho: 90, alto: 60, paleta: COLORES, fotogramas: [{ ancho: 90, alto: 60, indice: () => r.hasta(256) }] }));
caso('indice-fuera-de-la-paleta.gif', E.gif({ ...G, paleta: PAL.slice(0, 4), fotogramas: [{ ...F, minimo: 3 }] }));
for (const retirar of [0, 1, 2, 3, 4, 5]) caso(`anim-retirar${retirar}.gif`, E.gif({ ...G, vueltas: retirar, fotogramas: [{ ...F, retirar, retardo: retirar }, { ...chico, retirar }, { ...chico, x: 0, y: 9, retirar, retardo: 25 }, { ...chico, x: 14, y: 0, indice: () => 1, retirar }] }));
caso('anim-sin-vueltas.gif', E.gif({ ...G, comentario: 'x'.repeat(300), fotogramas: [F, chico] }));
caso('fotograma-que-se-sale.gif', E.gif({ ...G, fotogramas: [F, { ...chico, x: 18, y: 14 }] }));
caso('primero-mayor-que-la-pantalla.gif', E.gif({ ...G, ancho: 10, alto: 10, fotogramas: [F, chico] }));
caso('primero-pequeno.gif', E.gif({ ...G, fondo: 1, fotogramas: [chico, { ...F, transparente: 0 }] }));
caso('sin-final.gif', E.gif({ ...G, fotogramas: [F, chico], cola: [] }));
caso('basura-entre-fotogramas.gif', (() => { const a = E.gif({ ...G, fotogramas: [F], cola: [] }), b = E.gif({ ...G, fotogramas: [chico] }); return Buffer.concat([a, Buffer.from([0]), b.subarray(13 + 24)]); })());
const g = E.gif({ ...G, ancho: 60, alto: 50, fotogramas: [{ ...F, ancho: 60, alto: 50, indice: () => r.hasta(8) }] });
for (const t of [0.4, 0.8]) caso(`cortado-${t}.gif`, g.subarray(0, Math.floor(g.length * t)), 'lienzo');
caso('lzw-roto.gif', E.gif({ ...G, fotogramas: [{ ...F, crudo: E.lzw(Array.from({ length: 432 }, (_, i) => ajedrez(8)(i % 24, Math.floor(i / 24))), 3).map((v, i) => (i === 60 ? v ^ 255 : v)) }] }), 'lienzo');

// ------------------------------------------------------------------ BMP
const B = { ancho: 21, alto: 11 }, c24 = (x, y) => onda(x, y, 0) * 65536 + onda(x, y, 1) * 256 + onda(x, y, 2), con = (a) => (x, y) => a(x, y) * 16777216 + c24(x, y);
for (const cabecera of [12, 16, 40, 64, 108, 124]) {
  for (const bits of [1, 4, 8]) caso(`indices${bits}-cabecera${cabecera}.bmp`, E.bmp({ ...B, bits, cabecera, paleta: COLORES.slice(0, 2 ** bits), pixel: (x, y) => ajedrez(2 ** bits)(x, y) }));
  caso(`color24-cabecera${cabecera}.bmp`, E.bmp({ ...B, bits: 24, cabecera, pixel: c24 }));
}
caso('indices2.bmp', E.bmp({ ...B, bits: 2, paleta: COLORES.slice(0, 4), pixel: ajedrez(4) }));
caso('paleta-corta.bmp', E.bmp({ ...B, bits: 8, paleta: COLORES.slice(0, 9), pixel: ajedrez(20) }));
caso('arriba-abajo.bmp', E.bmp({ ...B, bits: 24, pixel: c24, arribaAbajo: true }));
caso('color16.bmp', E.bmp({ ...B, bits: 16, pixel: (x, y) => c24(x, y) & 0xffff }));
caso('color16-565.bmp', E.bmp({ ...B, bits: 16, compresion: 3, mascaras: [0xf800, 0x7e0, 0x1f], pixel: (x, y) => c24(x, y) & 0xffff }));
caso('color16-4444.bmp', E.bmp({ ...B, bits: 16, compresion: 3, cabecera: 108, mascaras: [0xf00, 0xf0, 0xf, 0xf000], pixel: (x, y) => (c24(x, y) * 7) & 0xffff }));
caso('color16-de-un-bit.bmp', E.bmp({ ...B, bits: 16, compresion: 3, mascaras: [0x8000, 0x4000, 0x3fff], pixel: (x, y) => (c24(x, y) * 7) & 0xffff }));
for (const [n, a] of Object.entries({ cero: () => 0, lleno: () => 255, variado: (x, y) => (x * 12 + y) & 255 })) {
  caso(`color32-alfa-${n}.bmp`, E.bmp({ ...B, bits: 32, pixel: con(a) }));
  caso(`color32-campos-alfa-${n}.bmp`, E.bmp({ ...B, bits: 32, compresion: 3, mascaras: [0xff0000, 0xff00, 0xff], pixel: con(a) }));
  for (const cabecera of [56, 108, 124]) caso(`color32-v${cabecera}-alfa-${n}.bmp`, E.bmp({ ...B, bits: 32, compresion: 3, cabecera, mascaras: [0xff0000, 0xff00, 0xff, 0xff000000], pixel: con(a) }));
}
caso('color32-otro-orden.bmp', E.bmp({ ...B, bits: 32, compresion: 3, mascaras: [0xff, 0x3ff00, 0xffc00000], pixel: con((x) => x * 9) }));
const RLE8 = [5, 1, 3, 2, 0, 4, 7, 8, 9, 10, 0, 0, 0, 3, 4, 5, 6, 0, 2, 3, 0, 2, 5, 2, 4, 9, 0, 0, 21, 3, 0, 0, 25, 4, 0, 1], RLE4 = [5, 0x12, 4, 0x33, 0, 5, 0x45, 0x67, 0x80, 0, 0, 0, 0, 2, 3, 2, 6, 0xab, 0, 0, 21, 0xcd, 0, 1];
caso('rle8.bmp', E.bmp({ ...B, bits: 8, compresion: 1, paleta: COLORES, datos: RLE8 }));
caso('rle4.bmp', E.bmp({ ...B, bits: 4, compresion: 2, paleta: COLORES.slice(0, 16), datos: RLE4 }));
caso('rle8-sin-final.bmp', E.bmp({ ...B, bits: 8, compresion: 1, paleta: COLORES, datos: RLE8.slice(0, 20) }), 'lienzo');
const b24 = E.bmp({ ...B, bits: 24, pixel: c24 }); caso('cortado.bmp', b24.subarray(0, 400), 'lienzo');
caso('desplazamiento-cero.bmp', E.bmp({ ...B, bits: 24, pixel: c24, desplazamiento: 0 }), 'lienzo');

// ------------------------------------------------------------------ ICO y CUR
const icono = (n, bits, pixel, extra = {}) => ({ ancho: n, alto: n, bits, datos: E.bmp({ ancho: n, alto: n, bits, pixel, paleta: bits <= 8 ? COLORES.slice(0, 2 ** bits) : [], icono: E.mascara(n, n, (x, y) => (x + y) % 5 === 0), ...extra }) });
for (const bits of [1, 4, 8, 24]) caso(`icono${bits}.ico`, E.ico([icono(16, bits, bits === 24 ? c24 : ajedrez(2 ** bits))]), 'lienzo');
caso('icono16.ico', E.ico([icono(16, 16, (x, y) => c24(x, y) & 0x7fff)]), 'lienzo');
caso('icono32-con-alfa.ico', E.ico([icono(16, 32, con((x, y) => (x * 16) & 255))]), 'lienzo');
caso('icono32-sin-alfa.ico', E.ico([icono(16, 32, c24)]), 'lienzo');
caso('icono-png.ico', E.ico([{ ancho: 20, alto: 14, bits: 32, datos: E.png(normal) }]), 'lienzo');
caso('varios-tamanos.ico', E.ico([icono(16, 8, ajedrez(200)), icono(32, 4, ajedrez(16)), icono(32, 24, c24), icono(24, 32, con(() => 200))]), 'lienzo');
caso('icono-sin-mascara.ico', E.ico([icono(16, 24, c24, { icono: [] })]), 'lienzo');
caso('medidas-falsas.ico', E.ico([{ ...icono(16, 24, c24), ancho: 48, alto: 48 }]), 'lienzo');
caso('cursor.cur', E.ico([{ ...icono(16, 24, c24), punto: [3, 7] }], 2), 'lienzo');

// ------------------------------------------------------------------ JPEG
const plano = (c, k = 1) => ({ muestra: (x, y) => onda(x * k, y * k, c) }), J = { ancho: 43, alto: 29 }, ycc = (h, v) => [{ id: 1, h, v, ...plano(0) }, { id: 2, h: 1, v: 1, ...plano(1, 2) }, { id: 3, h: 1, v: 1, ...plano(2, 2) }];
for (const [h, v] of [[1, 1], [2, 1], [1, 2], [2, 2], [4, 1], [1, 4], [4, 2]]) caso(`muestreo-${h}x${v}.jpg`, E.jpeg({ ...J, componentes: ycc(h, v), antes: [E.JFIF], reinicio: h === v ? 2 : 0 }), 'lienzo');
caso('muestreo-raro.jpg', E.jpeg({ ...J, componentes: [{ id: 1, h: 2, v: 2, ...plano(0) }, { id: 2, h: 1, v: 2, ...plano(1) }, { id: 3, h: 2, v: 1, ...plano(2) }], antes: [E.JFIF] }), 'lienzo');
caso('barridos-separados.jpg', E.jpeg({ ...J, componentes: ycc(2, 2), antes: [E.JFIF], barridos: [[0], [2], [1]], reinicio: 3 }), 'lienzo');
caso('un-solo-barrido-de-tres.jpg', E.jpeg({ ...J, componentes: ycc(2, 2), antes: [E.JFIF], barridos: [[0]] }), 'lienzo');
caso('tabla-de-16-bits.jpg', E.jpeg({ ...J, componentes: ycc(2, 1), tabla16: true }), 'lienzo');
caso('gris.jpg', E.jpeg({ ...J, componentes: [{ id: 1, h: 1, v: 1, ...plano(0) }] }), 'lienzo');
caso('gris-con-muestreo-2x2.jpg', E.jpeg({ ...J, componentes: [{ id: 1, h: 2, v: 2, ...plano(0) }] }), 'lienzo');
const tres = (ids) => [0, 1, 2].map((c) => ({ id: ids[c], h: 1, v: 1, ...plano(c) }));
caso('rgb-por-letras.jpg', E.jpeg({ ...J, componentes: tres([82, 71, 66]) }), 'lienzo');
caso('rgb-de-adobe.jpg', E.jpeg({ ...J, componentes: tres([1, 2, 3]), antes: [E.adobe(0)] }), 'lienzo');
caso('ycc-de-adobe.jpg', E.jpeg({ ...J, componentes: tres([82, 71, 66]), antes: [E.adobe(1)] }), 'lienzo');
caso('numeros-raros.jpg', E.jpeg({ ...J, componentes: tres([0, 5, 9]) }), 'lienzo');
const cuatro = [...tres([1, 2, 3]), { id: 4, h: 1, v: 1, muestra: (x, y) => 120 + onda(x, y, 1) / 2 }];
caso('cmyk.jpg', E.jpeg({ ...J, componentes: cuatro }), 'lienzo');
caso('cmyk-de-adobe.jpg', E.jpeg({ ...J, componentes: cuatro, antes: [E.adobe(0)] }), 'lienzo');
caso('ycck-de-adobe.jpg', E.jpeg({ ...J, componentes: cuatro, antes: [E.adobe(2)] }), 'lienzo');
caso('ycck-con-submuestreo.jpg', E.jpeg({ ...J, componentes: cuatro.map((c, i) => ({ ...c, h: i % 3 ? 1 : 2, v: i % 3 ? 1 : 2 })), antes: [E.adobe(2)] }), 'lienzo');
for (let n = 0; n <= 9; n++) caso(`orientacion-${n}.jpg`, E.jpeg({ ...J, componentes: ycc(2, 2), antes: [E.exif(n, n % 2 === 0)] }), 'lienzo');
const app2 = (p) => { const m = Math.ceil(p.length / 300), s = []; for (let i = m; i > 0; i--) s.push(E.marcador(0xe2, [...Buffer.from('ICC_PROFILE\0'), i, m, ...p.subarray((i - 1) * 300, i * 300)])); return s; };
caso('perfil-p3.jpg', E.jpeg({ ...J, componentes: ycc(1, 1), antes: app2(perfil('p3')) }), 'lienzo', 2);
for (const n of [1, 2, 3, 7, 8, 9, 15, 16, 17]) caso(`lado-${n}.jpg`, E.jpeg({ ancho: n, alto: 18 - n, componentes: ycc(2, 2) }), 'lienzo');

const tmp = mkdtempSync(join(tmpdir(), 'faro-casos-')), en = (f) => join(tmp, f), leer = (f) => readFileSync(en(f)), ejecutar = (o, a) => execFileSync(o, a, { cwd: tmp, stdio: ['ignore', 'pipe', 'ignore'] });
try {
  writeFileSync(en('foto.png'), E.png({ ancho: 61, alto: 47, color: 2, bits: 8, muestra: (x, y, c) => Math.min(255, Math.max(0, onda(x, y, c) + r.hasta(30) - 15)), filtro: () => 1 }));
  writeFileSync(en('velo.png'), E.png({ ancho: 61, alto: 47, color: 6, bits: 8, muestra: (x, y, c) => (c === 3 ? Math.min(255, Math.max(0, (x - 8) * 6)) : onda(x, y, c)), filtro: () => 1 }));
  writeFileSync(en('pocos.png'), E.png({ ancho: 61, alto: 47, color: 3, bits: 8, muestra: (x, y) => ((x >> 3) + (y >> 2)) % 9, filtro: () => 0, antes: [PLTE(9)] }));
  ejecutar('ffmpeg', ['-v', 'error', '-i', 'foto.png', '-pix_fmt', 'rgb24', 'foto.ppm']);
  // Progresivos con los barridos normales y con uno que afina bit a bit.
  writeFileSync(en('barridos.txt'), '0,1,2: 0-0, 0, 3;\n0: 1-5, 0, 3;\n2: 1-63, 0, 2;\n1: 1-63, 0, 2;\n0: 6-63, 0, 3;\n0,1,2: 0-0, 3, 2;\n0: 1-63, 3, 2;\n0,1,2: 0-0, 2, 1;\n0: 1-63, 2, 1;\n2: 1-63, 2, 1;\n1: 1-63, 2, 1;\n0,1,2: 0-0, 1, 0;\n1: 1-63, 1, 0;\n2: 1-63, 1, 0;\n0: 1-63, 1, 0;\n');
  for (const [n, o] of Object.entries({ 'progresivo-444': ['-progressive', '-sample', '1x1'], 'progresivo-420': ['-progressive', '-quality', '40'], 'progresivo-422': ['-progressive', '-sample', '2x1', '-restart', '3B'], 'progresivo-bit-a-bit': ['-scans', 'barridos.txt', '-quality', '95'], 'progresivo-gris': ['-progressive', '-grayscale'], 'optimizado': ['-optimize', '-quality', '30'], 'calidad-100': ['-quality', '100'], 'calidad-1': ['-quality', '1'] })) {
    ejecutar('cjpeg', [...o, '-outfile', 'x.jpg', 'foto.ppm']); caso(`${n}.jpg`, leer('x.jpg'), 'lienzo');
  }
  const base = E.jpeg({ ancho: 64, alto: 64, componentes: ycc(2, 2) }), conReinicios = E.jpeg({ ancho: 64, alto: 64, componentes: ycc(1, 1), reinicio: 4 });
  for (const t of [0.5, 0.8, 0.99]) caso(`cortado-${t}.jpg`, base.subarray(0, Math.floor(base.length * t)), 'lienzo');
  caso('sin-eoi.jpg', base.subarray(0, base.length - 2), 'lienzo');
  caso('eoi-antes-de-tiempo.jpg', Buffer.concat([base.subarray(0, base.length * 0.6), Buffer.from([0xff, 0xd9])]), 'lienzo');
  const marcas = []; conReinicios.forEach((v, i) => { if (v === 0xff && conReinicios[i + 1] >= 0xd0 && conReinicios[i + 1] <= 0xd7) marcas.push(i); });
  caso('falta-un-reinicio.jpg', Buffer.concat([conReinicios.subarray(0, marcas[4]), conReinicios.subarray(marcas[5])]), 'lienzo');
  caso('basura-en-un-tramo.jpg', (() => { const d = Buffer.from(conReinicios); for (let i = marcas[6] + 10; i < marcas[6] + 30; i++) d[i] = 0x5a; return d; })(), 'lienzo');
  caso('relleno-entre-marcadores.jpg', Buffer.concat([base.subarray(0, 2), Buffer.from([0xff, 0xff, 0xff, 0xfe, 0, 4, 1, 2]), base.subarray(2)]), 'lienzo');

  // WebP.
  const PERDIDAS = { q5: ['-q', '5'], q50: ['-q', '50'], q95: ['-q', '95'], 'filtro-sencillo': ['-q', '30', '-nostrong', '-f', '60'], 'filtro-fuerte': ['-q', '20', '-strong', '-f', '100', '-sharpness', '3'], 'nitidez-7': ['-q', '30', '-f', '40', '-sharpness', '7'], 'sin-filtro': ['-q', '40', '-f', '0'], 'un-segmento': ['-q', '40', '-segments', '1'], 'cuatro-partes': ['-q', '60', '-partition_limit', '0', '-m', '6', '-sns', '100'], rapido: ['-q', '60', '-m', '0'], fino: ['-q', '70', '-sharp_yuv'] };
  for (const [n, o] of Object.entries(PERDIDAS)) { ejecutar('cwebp', ['-quiet', ...o, 'foto.png', '-o', 'x.webp']); caso(`perdidas-${n}.webp`, leer('x.webp'), 'lienzo'); }
  for (const f of ['foto', 'velo', 'pocos']) for (const z of [0, 3, 6, 9]) { ejecutar('cwebp', ['-quiet', '-lossless', '-exact', '-z', String(z), `${f}.png`, '-o', 'x.webp']); caso(`sin-perdidas-${f}-${z}.webp`, leer('x.webp')); }
  for (const o of [['-alpha_filter', 'none'], ['-alpha_filter', 'best'], ['-alpha_filter', 'fast'], ['-alpha_method', '0'], ['-alpha_q', '30']]) { ejecutar('cwebp', ['-quiet', '-q', '60', ...o, 'velo.png', '-o', 'x.webp']); caso(`alfa${o.join('')}.webp`, leer('x.webp'), 'lienzo', 1); }
  for (const [w, h] of [[1, 1], [2, 1], [1, 2], [3, 3], [16, 16], [17, 1], [1, 17]]) { writeFileSync(en('n.png'), E.png({ ...normal, ancho: w, alto: h })); ejecutar('cwebp', ['-quiet', '-q', '70', '-noalpha', 'n.png', '-o', 'x.webp']); caso(`perdidas-${w}x${h}.webp`, leer('x.webp'), 'lienzo'); ejecutar('cwebp', ['-quiet', '-lossless', '-exact', 'n.png', '-o', 'x.webp']); caso(`sin-perdidas-${w}x${h}.webp`, leer('x.webp')); }
  writeFileSync(en('a.gif'), E.gif({ ...G, vueltas: 3, fotogramas: [F, { ...chico, retirar: 2 }, { ...chico, x: 1, y: 8, retirar: 3, retardo: 20 }, { ...F, transparente: 0, retardo: 1 }] }));
  ejecutar('gif2webp', ['-quiet', 'a.gif', '-o', 'x.webp']); caso('anim-de-gif.webp', leer('x.webp'));
  ejecutar('gif2webp', ['-quiet', '-lossy', '-q', '50', 'a.gif', '-o', 'x.webp']); caso('anim-con-perdidas.webp', leer('x.webp'), 'todo', 2);
  const cuadro = (n, m) => { writeFileSync(en(`${n}.png`), E.png({ ...normal, muestra: m })); ejecutar('cwebp', ['-quiet', '-lossless', '-exact', `${n}.png`, '-o', `${n}.webp`]); };
  cuadro('c0', velado); cuadro('c1', (x, y, c) => velado(y, x, c)); cuadro('c2', liso(20, 200, 90, 100));
  for (const modo of ['+0+b', '+1+b', '+0-b', '+1-b']) { ejecutar('webpmux', ['-frame', 'c0.webp', `+50+0+0${modo}`, '-frame', 'c1.webp', `+0+4+2${modo}`, '-frame', 'c2.webp', `+7000+10+6${modo}`, '-loop', '2', '-bgcolor', '255,255,0,0', '-o', 'x.webp']); caso(`anim${modo}.webp`, leer('x.webp'), 'todo', 2); }
  ejecutar('cwebp', ['-quiet', '-q', '60', 'foto.png', '-o', 'f.webp']); writeFileSync(en('p.icc'), perfil('p3')); writeFileSync(en('e.exif'), Buffer.from(E.tiff(6, true)));
  ejecutar('webpmux', ['-set', 'icc', 'p.icc', 'f.webp', '-o', 'x.webp']); caso('perfil-p3.webp', leer('x.webp'), 'lienzo', 2);
  ejecutar('webpmux', ['-set', 'exif', 'e.exif', 'f.webp', '-o', 'x.webp']); caso('exif-6.webp', leer('x.webp'), 'lienzo');
  ejecutar('cwebp', ['-quiet', '-lossless', 'foto.png', '-o', 'x.webp']); const sin = leer('x.webp'), perd = leer('f.webp');
  for (const t of [0.3, 0.7]) { caso(`cortado-sin-perdidas-${t}.webp`, sin.subarray(0, Math.floor(sin.length * t)), 'lienzo'); caso(`cortado-${t}.webp`, perd.subarray(0, Math.floor(perd.length * t)), 'lienzo'); }
} finally { rmSync(tmp, { recursive: true, force: true }); }

// ------------------------------------------------------------------ veredicto
const premultiplicar = (b) => { for (let k = 0; k < b.length; k += 4) for (let c = 0; c < 3; c++) b[k + c] = Math.round((b[k + c] * b[k + 3]) / 255); return b; };
for (const lienzo of [false, true]) {
  const estos = casos.filter((c) => (c.modo === 'lienzo') === lienzo);
  decodificar(estos.map((c) => [c.nombre, c.datos]), { lienzo }).forEach((s, i) => { estos[i].suyo = s; });
}
const partes = [], largo16 = (n) => { const b = Buffer.alloc(2); b.writeUInt16LE(n); return b; }, con32 = (d) => { const b = Buffer.alloc(4); b.writeUInt32LE(d.length); return [b, d]; };
for (const c of casos) {
  let esperado = { error: true }, pixeles = Buffer.alloc(0);
  if (!c.suyo.error) {
    const p = premultiplicar(c.suyo.pixeles);
    esperado = { ancho: c.suyo.ancho, alto: c.suyo.alto, tolerancia: c.tolerancia };
    if (c.modo === 'todo') Object.assign(esperado, { duraciones: c.suyo.duraciones, vueltas: c.suyo.vueltas });
    if (c.tolerancia) pixeles = deflateSync(p, { level: 9 }); else esperado.crc = crc32(p);
  }
  const n = Buffer.from(c.nombre);
  partes.push(largo16(n.length), n, ...con32(c.datos), ...con32(Buffer.from(JSON.stringify(esperado))), ...con32(pixeles));
}
const todo = Buffer.concat(partes), destino = new URL('../crates/image/tests/datos/', import.meta.url);
mkdirSync(destino, { recursive: true });
writeFileSync(new URL('casos.bin', destino), todo);
if (process.argv[2]) { mkdirSync(process.argv[2], { recursive: true }); for (const c of casos) writeFileSync(join(process.argv[2], c.nombre), c.datos); }
console.log(`${casos.length} casos (${casos.filter((c) => c.suyo.error).length} que Chromium no abre), ${todo.length} bytes`);
