#!/usr/bin/env node
// Escribe crates/html/tests/datos/codificaciones.json: lo que hace el `TextDecoder` de Chromium con todas las codificaciones.
//
//   node herramientas/html_decodificadores.mjs
//
// - `etiquetas`: a qué codificación se refiere cada nombre.
// - `parejas`: resumen FNV-1a de decodificar, una a una, las 65 536 parejas de bytes posibles detrás de cada prefijo.
// - `casos`: bytes al azar (en hexadecimal) y el texto que dan. Un error, U+FFFD, se ve en el propio texto.
//
// Chromium 159 se aparta de la norma en dos sitios. Las cuatro parejas de Big5 que valen por dos caracteres dan uno de control y medio sustituto:
// se corrigen. Y en ISO-2022-JP, cuando una secuencia de escape no se entiende, no vuelve a leer sus bytes como manda la norma: las parejas que
// empiezan por ESC se saltan, y la prueba lleva unas cuantas escritas a mano.
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { evaluar } from './html_oraculo.mjs';

const RAIZ = join(dirname(fileURLToPath(import.meta.url)), '..');
const etiquetas = [...readFileSync(join(RAIZ, 'crates/html/src/encoding/labels.rs'), 'utf8').matchAll(/^ {4}\("([^"]+)"/gm)].map((m) => m[1]);
const TODAS = ['UTF-8', 'UTF-16BE', 'UTF-16LE', 'IBM866', ...[2, 3, 4, 5, 6, 7, 8, '8-I', 10, 13, 14, 15, 16].map((n) => `ISO-8859-${n}`), 'KOI8-R', 'KOI8-U', 'macintosh', 'windows-874',
  ...[0, 1, 2, 3, 4, 5, 6, 7, 8].map((n) => `windows-125${n}`), 'x-mac-cyrillic', 'GBK', 'gb18030', 'Big5', 'EUC-JP', 'ISO-2022-JP', 'Shift_JIS', 'EUC-KR', 'x-user-defined'];
const PREFIJOS = [...TODAS.map((e) => [e, '']), ['UTF-8', 'e0'], ['UTF-8', 'ed'], ['UTF-8', 'e282'], ['UTF-8', 'f0'], ['UTF-8', 'f4'], ['UTF-8', 'f09f'], ['UTF-8', 'f48f'], ['UTF-16LE', '00d8'], ['UTF-16LE', '3dd8'], ['UTF-16LE', '41'], ['UTF-16BE', 'd8'],
  ['UTF-16BE', 'd83d'], ['UTF-16BE', 'dc00'], ['GBK', '8130'], ['gb18030', '8130'], ['gb18030', '8431'], ['gb18030', '9030'], ['gb18030', 'e332'], ['gb18030', 'fe39'], ['gb18030', '81308130'], ['EUC-JP', '8f'], ['EUC-JP', '8fa2'], ['EUC-JP', '8e'], ['ISO-2022-JP', '1b2442'],
  ['ISO-2022-JP', '1b2440'], ['ISO-2022-JP', '1b284a'], ['ISO-2022-JP', '1b2849'], ['ISO-2022-JP', '1b244224'], ['Shift_JIS', '81'], ['Big5', 'fe'], ['EUC-KR', '81']];

const DOBLES = { 0x8862: '\u00ca\u0304', 0x8864: '\u00ca\u030c', 0x88a3: '\u00ea\u0304', 0x88a5: '\u00ea\u030c' };

function parejas([e, prefijo]) {
  const previo = prefijo.match(/../g)?.map((h) => parseInt(h, 16)) ?? [];
  const bytes = new Uint8Array([...previo, 0, 0]), n = previo.length, d = new TextDecoder(e, { ignoreBOM: true }), u = new TextEncoder();
  let h = 0x811c9dc5;
  for (let a = 0; a < 256; a++) for (let b = 0; b < 256; b++) {
    if (e === 'ISO-2022-JP' && a === 0x1b) continue;
    bytes[n] = a; bytes[n + 1] = b;
    for (const x of u.encode(((e === 'Big5' && !prefijo && DOBLES[a * 256 + b]) || d.decode(bytes)) + '\n')) h = Math.imul(h ^ x, 0x01000193) >>> 0;
  }
  return h;
}

function casos([e, semilla]) {
  let s = semilla;
  const azar = (n) => { s = (s + 0x6d2b79f5) >>> 0; let t = Math.imul(s ^ (s >>> 15), 1 | s); t ^= t + Math.imul(t ^ (t >>> 7), 61 | t); return ((t ^ (t >>> 14)) >>> 0) % n; };
  for (let i = 0; i < 5; i++) azar(2);
  const sueltos = [0x1b, 0x24, 0x28, 0x42, 0x40, 0x4a, 0x49, 0x8e, 0x8f, 0x80, 0xff, 0xa0, 0x30, 0x39, 0x81, 0xfe, 0xd8, 0xdc, 0, 0x5c, 0x7e, 0x22, 0x3c];
  const zonas = [() => azar(256), () => 0x20 + azar(95), () => 0xa1 + azar(94), () => 0x81 + azar(126), () => sueltos[azar(sueltos.length)]];
  const zona = [...zonas, ...zonas.slice(2)][azar(8)];
  const bytes = Array.from({ length: 1 + azar(30) }, () => (azar(4) ? zona : zonas[azar(5)])());
  const seguro = e === 'ISO-2022-JP' ? bytes.flatMap((b) => (azar(6) ? [b] : [0x1b, 0x24, 0x42, b])) : bytes;
  return [e, seguro.map((b) => b.toString(16).padStart(2, '0')).join(''), new TextDecoder(e, { ignoreBOM: true }).decode(new Uint8Array(seguro))];
}

const enPagina = (f, lista) => evaluar(`(() => { const DOBLES = ${JSON.stringify(DOBLES)}; return ${JSON.stringify(lista)}.map(${f}); })()`);
const salida = { etiquetas: await enPagina((e) => { try { return [e, new TextDecoder(e).encoding]; } catch { return [e, null]; } }, etiquetas), parejas: [], casos: [] };
for (let i = 0; i < PREFIJOS.length; i += 6) {
  const lote = PREFIJOS.slice(i, i + 6);
  (await enPagina(parejas, lote)).forEach((h, j) => salida.parejas.push([...lote[j], h]));
}
salida.casos = await enPagina(casos, TODAS.flatMap((e, i) => Array.from({ length: /^(windows|ISO-8859|KOI|IBM|mac|x-)/.test(e) ? 4 : 40 }, (_, j) => [e, i * 1000 + j])));
const lineas = (l) => l.map((x) => '  ' + JSON.stringify(x)).join(',\n');
writeFileSync(join(RAIZ, 'crates/html/tests/datos/codificaciones.json'), '{\n' + Object.entries(salida).map(([c, l]) => `"${c}": [\n${lineas(l)}\n]`).join(',\n') + '\n}\n');
console.log(salida.etiquetas.length, 'etiquetas,', salida.parejas.length, 'prefijos,', salida.casos.length, 'casos');
