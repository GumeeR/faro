#!/usr/bin/env node
// Envuelve las fuentes de prueba en WOFF y WOFF2. No comparte código con el lector, y Chromium abre lo que sale.
//
//   node crates/font/tests/datos/envolver.mjs     escribe junto a este archivo:
//     faro-test.woff           cada tabla con zlib, o tal cual si no encoge
//     faro-test.woff2          con `glyf`, `loca` y `hmtx` escritas de la otra manera
//     faro-variable.woff2      todas las tablas como están
//     faro-coleccion.woff2     dos fuentes, faro-test y faro-capas, que comparten las tablas iguales
import { readFileSync, writeFileSync } from 'node:fs';
import { brotliCompressSync, deflateSync } from 'node:zlib';

const AQUI = import.meta.dirname + '/';
const CONOCIDAS = ('cmap head hhea hmtx maxp name OS/2 post cvt_ fpgm glyf loca prep CFF_ VORG EBDT EBLC gasp hdmx kern LTSH PCLT VDMX vhea vmtx BASE '
  + 'GDEF GPOS GSUB EBSC JSTF MATH CBDT CBLC COLR CPAL SVG_ sbix acnt avar bdat bloc bsln cvar fdsc feat fmtx fvar gvar hsty just lcar mort morx opbd '
  + 'prop trak Zapf Silf Glat Gloc Feat Sill').split(' ').map((t) => t.replace('_', ' '));

const u8 = (...v) => Buffer.from(v);
const u16 = (...v) => Buffer.concat(v.map((n) => { const b = Buffer.alloc(2); b.writeUInt16BE(n & 0xffff); return b; }));
const u32 = (...v) => Buffer.concat(v.map((n) => { const b = Buffer.alloc(4); b.writeUInt32BE(n >>> 0); return b; }));
const corto = (n) => (n < 253 ? u8(n) : n < 506 ? u8(255, n - 253) : n < 762 ? u8(254, n - 506) : Buffer.concat([u8(253), u16(n)]));
const largo = (n) => { const b = [n & 127]; while ((n = Math.floor(n / 128)) > 0) b.unshift(n & 127 | 128); return u8(...b); };
const relleno = (b) => Buffer.concat([b, Buffer.alloc(-b.length & 3)]);

function leer(nombre) {
  const d = readFileSync(AQUI + nombre), tablas = [];
  for (let i = 0; i < d.readUInt16BE(4); i++) {
    const p = 12 + 16 * i, en = d.readUInt32BE(p + 8);
    tablas.push({ tag: d.toString('latin1', p, p + 4), suma: d.readUInt32BE(p + 4), datos: d.subarray(en, en + d.readUInt32BE(p + 12)) });
  }
  return { tipo: d.subarray(0, 4), tablas };
}

function woff({ tipo, tablas }) {
  let en = 44 + 20 * tablas.length, total = 12 + 16 * tablas.length;
  const directorio = [], cuerpo = [];
  for (const { tag, suma, datos } of tablas) {
    const z = deflateSync(datos), util = z.length < datos.length ? z : datos;
    directorio.push(Buffer.from(tag, 'latin1'), u32(en, util.length, datos.length, suma));
    cuerpo.push(relleno(util));
    en += relleno(util).length;
    total += relleno(datos).length;
  }
  return Buffer.concat([Buffer.from('wOFF'), tipo, u32(en), u16(tablas.length, 0), u32(total), u16(1, 0), u32(0, 0, 0, 0, 0), ...directorio, ...cuerpo]);
}

// Los puntos de un glifo sencillo de `glyf`.
function puntos(g, contornos) {
  const finales = Array.from({ length: contornos }, (_, i) => g.readUInt16BE(10 + 2 * i)), n = finales.at(-1) + 1;
  const instrucciones = g.readUInt16BE(10 + 2 * contornos);
  let p = 12 + 2 * contornos;
  const programa = g.subarray(p, p += instrucciones), marcas = [];
  while (marcas.length < n) { const m = g[p++]; marcas.push(m); if (m & 8) for (let r = g[p++]; r > 0; r--) marcas.push(m); }
  const eje = (byte, igual) => { let v = 0; return marcas.map((m) => { if (m & byte) v += m & igual ? g[p++] : -g[p++]; else if (!(m & igual)) { v += g.readInt16BE(p); p += 2; } return v; }); };
  const xs = eje(2, 16), ys = eje(4, 32);
  return { finales, programa, lista: marcas.map((m, i) => ({ x: xs[i], y: ys[i], fuera: !(m & 1) })) };
}

function paso(dx, dy) {
  const [ax, ay] = [Math.abs(dx), Math.abs(dy)], sx = dx > 0 ? 1 : 0, sy = dy > 0 ? 1 : 0, s = sx + 2 * sy;
  if (dx === 0 && ay < 1280) return [(ay >> 8 << 1) + sy, ay & 255];
  if (dy === 0 && ax < 1280) return [10 + (ax >> 8 << 1) + sx, ax & 255];
  if (ax < 65 && ay < 65) return [20 + (ax - 1 & 48) + ((ay - 1 & 48) >> 2) + s, (ax - 1 & 15) << 4 | ay - 1 & 15];
  if (ax < 769 && ay < 769) return [84 + 12 * (ax - 1 >> 8) + 4 * (ay - 1 >> 8) + s, ax - 1 & 255, ay - 1 & 255];
  if (ax < 4096 && ay < 4096) return [120 + s, ax >> 4, (ax & 15) << 4 | ay >> 8, ay & 255];
  return [124 + s, ax >> 8, ax & 255, ay >> 8, ay & 255];
}

function transformar(tablas) {
  const dar = (tag) => tablas.find((t) => t.tag === tag).datos;
  const cuantos = dar('maxp').readUInt16BE(4), loca = dar('loca'), glyf = dar('glyf'), formato = dar('head').readUInt16BE(50);
  const en = (i) => (formato ? loca.readUInt32BE(4 * i) : 2 * loca.readUInt16BE(2 * i));
  const flujos = Array.from({ length: 7 }, () => []), mapa = Buffer.alloc(4 * Math.ceil(cuantos / 32)), bordes = [];
  const [contornos, cuentas, marcas, glifos, compuestos, cajas, programas] = flujos;
  for (let i = 0; i < cuantos; i++) {
    const g = glyf.subarray(en(i), en(i + 1)), conCaja = () => { mapa[i >> 3] |= 128 >> (i & 7); cajas.push(g.subarray(2, 10)); };
    bordes.push(g.length ? g.readInt16BE(2) : 0);
    if (!g.length) { contornos.push(u16(0)); continue; }
    const n = g.readInt16BE(0);
    contornos.push(u16(n));
    if (n < 0) {
      conCaja();
      let p = 10, m;
      do { m = g.readUInt16BE(p); p += 4 + (m & 1 ? 4 : 2) + (m & 8 ? 2 : m & 64 ? 4 : m & 128 ? 8 : 0); } while (m & 32);
      compuestos.push(g.subarray(10, p));
      if (m & 256) { const l = g.readUInt16BE(p); glifos.push(corto(l)); programas.push(g.subarray(p + 2, p + 2 + l)); }
      continue;
    }
    const { finales, programa, lista } = puntos(g, n);
    finales.forEach((f, k) => cuentas.push(corto(f - (k ? finales[k - 1] : -1))));
    let [x, y] = [0, 0];
    for (const v of lista) { const [m, ...resto] = paso(v.x - x, v.y - y); marcas.push(u8(m | (v.fuera ? 128 : 0))); glifos.push(u8(...resto)); [x, y] = [v.x, v.y]; }
    glifos.push(corto(programa.length)); programas.push(programa);
    const [xs, ys] = [lista.map((v) => v.x), lista.map((v) => v.y)], caja = [Math.min(...xs), Math.min(...ys), Math.max(...xs), Math.max(...ys)];
    if (caja.some((v, k) => v !== g.readInt16BE(2 + 2 * k))) conCaja();
  }
  cajas.unshift(mapa);
  const trozos = flujos.map((f) => Buffer.concat(f));
  const nuevo = Buffer.concat([u16(0, 0, cuantos, formato), u32(...trozos.map((t) => t.length)), ...trozos]);
  const hmtx = dar('hmtx'), avances = dar('hhea').readUInt16BE(34);
  const margen = (i) => hmtx.readInt16BE(i < avances ? 4 * i + 2 : 2 * avances + 2 * i);
  const faltan = [bordes.slice(0, avances).every((b, i) => b === margen(i)), bordes.slice(avances).every((b, i) => b === margen(avances + i))];
  const resto = bordes.map((_, i) => i).filter((i) => !faltan[i < avances ? 0 : 1]).map((i) => u16(margen(i)));
  const metricas = Buffer.concat([u8(faltan[0] + 2 * faltan[1]), ...bordes.slice(0, avances).map((_, i) => u16(hmtx.readUInt16BE(4 * i))), ...resto]);
  console.log('  márgenes que se callan:', faltan.join(' '));
  return tablas.map((t) => (t.tag === 'glyf' ? { ...t, otro: nuevo } : t.tag === 'loca' ? { ...t, otro: Buffer.alloc(0) }
    : t.tag === 'hmtx' && faltan.includes(true) ? { ...t, otro: metricas } : t));
}

function woff2(fuentes, tipo = fuentes[0].tipo) {
  const tablas = [], fuente = [];
  for (const f of fuentes) fuente.push(f.tablas.map((t) => {
    // `glyf` y `loca` van juntas y no se comparten sueltas.
    let i = tablas.findIndex((o) => o.tag === t.tag && o.datos.equals(t.datos) && !['glyf', 'loca'].includes(t.tag));
    if (i < 0) { tablas.push(t); i = tablas.length - 1; }
    return i;
  }));
  const directorio = tablas.map((t) => {
    const n = CONOCIDAS.indexOf(t.tag), contorno = ['glyf', 'loca'].includes(t.tag), version = contorno ? (t.otro ? 0 : 3) : t.otro ? 1 : 0;
    return Buffer.concat([u8((n < 0 ? 63 : n) | version << 6), n < 0 ? Buffer.from(t.tag, 'latin1') : u8(), largo(t.datos.length), t.otro ? largo(t.otro.length) : u8()]);
  });
  if (fuentes.length > 1) {
    directorio.push(u32(0x00010000), corto(fuentes.length));
    fuentes.forEach((f, i) => directorio.push(corto(fuente[i].length), f.tipo, ...fuente[i].map(corto)));
  }
  const flujo = brotliCompressSync(Buffer.concat(tablas.map((t) => t.otro ?? t.datos))), dir = Buffer.concat(directorio);
  const total = 12 + 16 * tablas.length + tablas.reduce((n, t) => n + relleno(t.datos).length, 0);
  const cuerpo = relleno(Buffer.concat([dir, flujo]));
  return Buffer.concat([Buffer.from('wOF2'), tipo, u32(48 + cuerpo.length), u16(tablas.length, 0), u32(total, flujo.length), u16(1, 0), u32(0, 0, 0, 0, 0), cuerpo]);
}

const escribir = (nombre, datos) => { writeFileSync(AQUI + nombre, datos); console.log(nombre, datos.length); };
const otra = (f) => ({ ...f, tablas: transformar(f.tablas) });
// En una colección, cada `loca` tiene que ir justo detrás de su `glyf`. Con una sola fuente da igual.
const juntas = (f) => { const loca = f.tablas.filter((t) => t.tag === 'loca');
  return { ...f, tablas: f.tablas.filter((t) => t.tag !== 'loca').flatMap((t) => (t.tag === 'glyf' ? [t, ...loca] : [t])) }; };
const prueba = leer('faro-test.ttf');
escribir('faro-test.woff', woff(prueba));
escribir('faro-test.woff2', woff2([otra(prueba)]));
escribir('faro-variable.woff2', woff2([leer('faro-variable.ttf')]));
escribir('faro-coleccion.woff2', woff2([juntas(otra(prueba)), juntas(leer('faro-capas.ttf'))], Buffer.from('ttcf')));
