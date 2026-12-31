#!/usr/bin/env node
// Escenas de referencia de `crates/gfx`: el mismo dibujo hecho en un <canvas> de Chromium y en nuestro lienzo.
//
//   node herramientas/gfx-escenas.mjs            regenera crates/gfx/tests/datos/escenas.{json,bin}
//   node herramientas/gfx-escenas.mjs mezcla/    solo comprueba en el navegador las escenas cuyo nombre empieza así
//
// Cada escena se escribe con la API de canvas, pero sobre un doble que apunta las llamadas. La lista de llamadas va a
// `escenas.json`, que interpretan tanto la página que se abre en el oráculo como `crates/gfx/tests/comun/contexto.rs`.
// Los píxeles de `getImageData` van a `escenas.bin` comprimidos con las instrucciones de QOI (qoiformat.org), sin cabecera.
//
// Cada escena dice cuánto puede apartarse nuestro dibujo del de Chromium, en niveles de 255: la media de todos los canales
// de todos los píxeles y el peor. El peor sale alto en los bordes: el Skia de Chromium redondea a cuartos de píxel la altura
// de los vértices, que son hasta 32 niveles en un borde casi horizontal, y parte las curvas en muy pocas rectas (un disco de
// radio 9 son 16, y mide 0,17 píxeles de menos), que son hasta 80. Para comprobar que el área exacta es la nuestra, las
// escenas de geometría llevan además una versión **fina**: Chromium dibuja 16 veces más grande y se promedia.
import { execFileSync } from 'node:child_process';
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { ESCENAS, IMAGENES } from './gfx-escenas-lista.mjs';

const aqui = dirname(fileURLToPath(import.meta.url));

// ------------------------------------------------------------------ esto corre dentro de la página
const PAGINA = String.raw`
const FINO = 16;
const imagenes = {};
for (const [nombre, { w, h, hex }] of Object.entries(IMAGENES)) {
  const c = Object.assign(document.createElement('canvas'), { width: w, height: h }), x = c.getContext('2d', { willReadFrequently: true });
  const d = x.createImageData(w, h);
  for (let i = 0; i < d.data.length; i++) d.data[i] = parseInt(hex.slice(2 * i, 2 * i + 2), 16);
  x.putImageData(d, 0, 0); imagenes[nombre] = { lienzo: c, datos: d };
}
// canvas no tiene sombras de caja: se dibuja como imagen un SVG con un <div> dentro, que se amplía sin perder nitidez.
const cajas = {};
async function preparar({ w, h, ops }) {
  for (const op of ops) if (op[0] === 'caja' && !cajas[op]) {
    const [, [x, y, ancho, alto], radios, sombra] = op, eje = (i) => radios.map((r) => r[i] + 'px').join(' ');
    const estilo = 'position:absolute;left:' + x + 'px;top:' + y + 'px;width:' + ancho + 'px;height:' + alto + 'px;border-radius:' + eje(0) + '/' + eje(1) + ';box-shadow:' + sombra;
    const svg = '<svg xmlns="http://www.w3.org/2000/svg" width="' + w + '" height="' + h + '"><foreignObject width="100%" height="100%"><div xmlns="http://www.w3.org/1999/xhtml" style="' + estilo + '"/></foreignObject></svg>';
    cajas[op] = Object.assign(new Image(), { src: 'data:image/svg+xml,' + encodeURIComponent(svg) });
    await cajas[op].decode();
  }
}
// Repite las llamadas de una escena. Con escala, antepone una ampliación a todo lo que toca la transformación.
function repetir(x, ops, escala) {
  const objetos = {}, valor = (v) => (v && v.ref !== undefined ? objetos[v.ref] : v && v.img ? imagenes[v.img].lienzo : v && v.datos ? imagenes[v.datos].datos : v);
  x.scale(escala, escala);
  for (const [op, ...args] of ops) {
    const a = args.map(valor);
    if (op === 'crear') objetos[a[0]] = x[a[1]](...a.slice(2).map(valor));
    else if (op === 'llamar') {
      if (a[1] === 'setTransform') objetos[args[0]].setTransform(new DOMMatrix(a.slice(2))); else objetos[args[0]][a[1]](...a.slice(2)); }
    else if (op === 'poner') x[a[0]] = a[1];
    else if (op === 'setTransform') x.setTransform(...a.map((v) => v * escala));
    else if (op === 'caja') x.drawImage(cajas[[op, ...args]], 0, 0);
    else x[op](...a);
  }
}
function pintar(e, escala) {
  const c = Object.assign(document.createElement('canvas'), { width: e.w * escala, height: e.h * escala });
  const x = c.getContext('2d', { willReadFrequently: true });
  repetir(x, e.ops, escala);
  return x.getImageData(0, 0, c.width, c.height).data;
}
function fina(e) {
  const d = pintar(e, FINO), out = new Uint8ClampedArray(e.w * e.h * 4), fila = e.w * FINO;
  for (let y = 0; y < e.h; y++) for (let x = 0; x < e.w; x++) {
    const s = [0, 0, 0, 0];
    for (let j = 0; j < FINO; j++) for (let i = 0; i < FINO; i++) {
      const p = ((y * FINO + j) * fila + x * FINO + i) * 4, a = d[p + 3];
      s[0] += d[p] * a; s[1] += d[p + 1] * a; s[2] += d[p + 2] * a; s[3] += a; }
    const q = (y * e.w + x) * 4;
    for (let k = 0; k < 3; k++) out[q + k] = s[3] ? Math.round(s[k] / s[3]) : 0;
    out[q + 3] = Math.round(s[3] / (FINO * FINO));
  }
  return out;
}
function qoi(d) {
  const out = [], tabla = new Uint32Array(64), clave = (r, g, b, a) => ((r << 24) | (g << 16) | (b << 8) | a) >>> 0;
  let [r, g, b, a] = [0, 0, 0, 255], seguidos = 0;
  for (let i = 0; i < d.length; i += 4) {
    const [R, G, B, A] = d.subarray(i, i + 4);
    if (R === r && G === g && B === b && A === a) { if (++seguidos === 62) { out.push(0xc0 | 61); seguidos = 0; } continue; }
    if (seguidos) { out.push(0xc0 | (seguidos - 1)); seguidos = 0; }
    const h = (R * 3 + G * 5 + B * 7 + A * 11) % 64;
    const [dr, dg, db] = [((R - r + 128) & 255) - 128, ((G - g + 128) & 255) - 128, ((B - b + 128) & 255) - 128];
    if (tabla[h] === clave(R, G, B, A)) out.push(h);
    else if (A !== a) out.push(0xff, R, G, B, A);
    else if (dr >= -2 && dr < 2 && dg >= -2 && dg < 2 && db >= -2 && db < 2) out.push(0x40 | ((dr + 2) << 4) | ((dg + 2) << 2) | (db + 2));
    else if (dg >= -32 && dg < 32 && dr - dg >= -8 && dr - dg < 8 && db - dg >= -8 && db - dg < 8) out.push(0x80 | (dg + 32), ((dr - dg + 8) << 4) | (db - dg + 8));
    else out.push(0xfe, R, G, B);
    tabla[h] = clave(R, G, B, A); [r, g, b, a] = [R, G, B, A];
  }
  if (seguidos) out.push(0xc0 | (seguidos - 1));
  return btoa(String.fromCharCode(...out));
}
async function correr() {
  for (const e of ESCENAS) await preparar(e);
  return ESCENAS.map((e) => [qoi(pintar(e, 1)), e.fina ? qoi(fina(e)) : '']);
}
`;

const filtro = process.argv[2] ?? '';
const elegidas = ESCENAS.filter((e) => e.nombre.startsWith(filtro));
const tmp = mkdtempSync(join(tmpdir(), 'gfx-escenas-'));
const pixeles = [];
try {
  // Por lotes: cada consulta al oráculo tiene ocho segundos.
  const LOTE = 40;
  for (let i = 0; i < elegidas.length; i += LOTE) {
    const pagina = join(tmp, `lote-${i}.html`);
    writeFileSync(pagina, `<!doctype html><meta charset=utf-8><script>const IMAGENES=${JSON.stringify(IMAGENES)}, ESCENAS=${JSON.stringify(elegidas.slice(i, i + LOTE))};${PAGINA}</script>`);
    const salida = execFileSync('node', [join(aqui, 'oraculo.mjs'), 'evaluar', pagina, 'correr()'], { encoding: 'utf8', maxBuffer: 1 << 28 });
    pixeles.push(...JSON.parse(salida).map((par) => par.map((t) => Buffer.from(t, 'base64'))));
  }
} finally { rmSync(tmp, { recursive: true, force: true }); }

if (filtro) { console.log(`${elegidas.length} escenas dibujadas; no se guarda nada`); process.exit(); }
const datos = join(aqui, '..', 'crates', 'gfx', 'tests', 'datos');
mkdirSync(datos, { recursive: true });
const lineas = elegidas.map((e, i) => JSON.stringify({ ...e, bytes: pixeles[i].map((b) => b.length) }));
writeFileSync(join(datos, 'escenas.json'), `{"generado":"herramientas/gfx-escenas.mjs","imagenes":${JSON.stringify(IMAGENES)},"escenas":[\n${lineas.join(',\n')}\n]}\n`);
const todo = Buffer.concat(pixeles.flat());
writeFileSync(join(datos, 'escenas.bin'), todo);
console.log(`${elegidas.length} escenas, ${(todo.length / 1024).toFixed(0)} KB de píxeles`);
