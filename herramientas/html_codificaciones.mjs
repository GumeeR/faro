#!/usr/bin/env node
// Escribe las tablas de las codificaciones antiguas: crates/html/src/encoding/single_byte.rs y crates/html/src/encoding/tables/*.txt.
//
//   node herramientas/html_codificaciones.mjs               las escribe
//   node herramientas/html_codificaciones.mjs --comparar    dice en qué se diferencian las de Chromium y las de Node
//
// Se obtienen preguntando a un `TextDecoder` por cada secuencia de bytes posible. El de Chromium sigue las tablas de la norma; el de Node usa
// las de ICU, a las que en Big5 les falta el suplemento de Hong Kong y en EUC-KR las sílabas que no estaban en KS X 1001.
import { writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { evaluar } from './html_oraculo.mjs';

const DESTINO = join(dirname(fileURLToPath(import.meta.url)), '../crates/html/src/encoding');
const DE_UN_BYTE = ['IBM866', ...[2, 3, 4, 5, 6, 7, 8, 10, 13, 14, 15, 16].map((n) => `ISO-8859-${n}`), 'KOI8-R', 'KOI8-U', 'macintosh', 'windows-874',
  ...[0, 1, 2, 3, 4, 5, 6, 7, 8].map((n) => `windows-125${n}`), 'x-mac-cyrillic'];

/** Corre igual en Node que en la página. Los huecos son U+FFFD. */
function leerTablas(deUnByte) {
  const HUECO = 0xfffd;
  const lector = (etiqueta) => {
    const d = new TextDecoder(etiqueta, { fatal: true, ignoreBOM: true });
    return (...bytes) => { try { const c = [...d.decode(new Uint8Array(bytes))]; return c.length === 1 ? c[0].codePointAt(0) : HUECO; } catch { return HUECO; } };
  };
  const rango = (de, a) => Array.from({ length: a - de + 1 }, (_, i) => de + i);
  /** Una tabla por filas. `usoPrivado` dice si los caracteres de esa zona son de la norma o inventados. */
  const tabla = (filas, columnas, leer, usoPrivado = false) => filas.map((f) => columnas.map((c) => {
    const v = leer(f, c);
    return !usoPrivado && v >= 0xe000 && v <= 0xf8ff ? HUECO : v;
  }));
  const simples = Object.fromEntries(deUnByte.map((e) => { const leer = lector(e); return [e, rango(0x80, 0xff).map((b) => { const v = leer(b); return v === HUECO ? 0 : v; })]; }));
  const kanji = rango(0xa1, 0xfe), dosZonas = (alta, fin) => [...rango(0x40, 0x7e), ...rango(alta, fin)];
  const sjis = lector('shift_jis'), eucjp = lector('euc-jp'), euckr = lector('euc-kr'), big5 = lector('big5'), gb = lector('gb18030');
  // En Shift_JIS cada primer byte lleva dos filas seguidas de JIS X 0208.
  const jis0208 = tabla([...rango(0x81, 0x9f), ...rango(0xe0, 0xfc)], dosZonas(0x80, 0xfc), sjis).flatMap((f) => [f.slice(0, 94), f.slice(94)]);
  const tramos = [];
  let anterior = -2;
  for (let p = 0; p <= 39419; p++) {
    const v = gb(0x81 + Math.floor(p / 12600), 0x30 + Math.floor(p / 1260) % 10, 0x81 + Math.floor(p / 10) % 126, 0x30 + p % 10);
    // La norma pone aparte la posición 7457, que está fuera de su sitio.
    if (p === 7457) continue;
    if (v !== anterior + (p === 7458 ? 2 : 1)) tramos.push([p, v]);
    anterior = v;
  }
  return { simples, tramos: [...tramos, [189000, 0x10000]], tablas: {
    jis0208, jis0212: tabla(kanji, kanji, (f, c) => eucjp(0x8f, f, c)), euc_kr: tabla(rango(0x81, 0xfe), rango(0x41, 0xfe), euckr),
    big5: tabla(rango(0x81, 0xfe), dosZonas(0xa1, 0xfe), big5), gb18030: tabla(rango(0x81, 0xfe), dosZonas(0x80, 0xfe), gb, true) } };
}

const deNode = () => leerTablas(DE_UN_BYTE);
const deChromium = () => evaluar(`(${leerTablas})(${JSON.stringify(DE_UN_BYTE)})`);

if (process.argv[2] === '--comparar') {
  const [n, c] = [deNode(), await deChromium()];
  for (const [e, t] of Object.entries(c.simples)) t.forEach((v, i) => { if (v !== n.simples[e][i]) console.log(e, (0x80 + i).toString(16), 'Chromium', v.toString(16), 'Node', n.simples[e][i].toString(16)); });
  if (JSON.stringify(n.tramos) !== JSON.stringify(c.tramos)) console.log('tramos de gb18030: distintos', n.tramos.length, c.tramos.length);
  for (const [e, t] of Object.entries(c.tablas)) {
    const d = t.flatMap((f, i) => f.map((v, j) => [i, j, v, n.tablas[e][i][j]])).filter(([, , a, b]) => a !== b);
    console.log(e, d.length, 'diferencias de', t.flat().filter((v) => v !== 0xfffd).length, d.slice(0, 12).map(([i, j, a, b]) => `${i}/${j} ${a.toString(16)} ${b.toString(16)}`).join(', '));
  }
} else {
  const { simples, tramos, tablas } = process.argv[2] === '--node' ? deNode() : await deChromium();
  for (const [nombre, filas] of Object.entries(tablas)) {
    // Las filas vacías del final sobran.
    while (filas.at(-1).every((v) => v === 0xfffd)) filas.pop();
    writeFileSync(join(DESTINO, 'tables', nombre + '.txt'), filas.map((f) => String.fromCodePoint(...f) + '\n').join(''));
  }
  const variante = (e) => e.replace(/^x-mac/, 'Mac').replace(/^ISO-/, 'Iso').replace(/^IBM/, 'Ibm').replace(/^KOI/, 'Koi').replace(/^windows-/, 'Windows').replace(/^macintosh/, 'Macintosh')
    .replace(/^MacCyrillic|^Mac-cyrillic/, 'MacCyrillic').replace(/^Iso8859-/, 'Iso8859_').replace(/^Koi8-/, 'Koi8');
  const numeros = (l) => l.map((v) => `0x${v.toString(16)}`).join(', ');
  writeFileSync(join(DESTINO, 'single_byte.rs'), `//! Las codificaciones de un byte por carácter, y los tramos de gb18030.
//!
//! Generado por \`herramientas/html_codificaciones.mjs\`. No se edita a mano.

use super::Encoding;

/// Lo que valen los bytes \`0x80\` a \`0xff\`. Los que no se usan son ceros.
pub(super) fn table(encoding: Encoding) -> &'static [u16; 128] {
    match encoding {
${Object.keys(simples).map((e) => `        Encoding::${variante(e)}${e === 'ISO-8859-8' ? ' | Encoding::Iso8859_8I' : ''} => &${e.toUpperCase().replaceAll('-', '_')},`).join('\n')}
        // Las demás no son de un byte.
        _ => &[0; 128],
    }
}
${Object.entries(simples).map(([e, t]) => `\n#[rustfmt::skip]\nconst ${e.toUpperCase().replaceAll('-', '_')}: [u16; 128] = [\n${Array.from({ length: 8 }, (_, i) => '    ' + numeros(t.slice(i * 16, i * 16 + 16)) + ',\n').join('')}];\n`).join('')}
/// Dónde empieza cada tramo de caracteres seguidos entre los de cuatro bytes de gb18030: posición y código.
#[rustfmt::skip]
pub(super) const GB18030_RANGES: [(u32, u32); ${tramos.length}] = [
${Array.from({ length: Math.ceil(tramos.length / 8) }, (_, i) => '    ' + tramos.slice(i * 8, i * 8 + 8).map(([p, v]) => `(${p}, 0x${v.toString(16)})`).join(', ') + ',\n').join('')}];
`);
}
