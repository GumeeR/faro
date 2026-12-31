#!/usr/bin/env node
// Escribe crates/js-syntax/src/lexer/identifiers.rs: qué caracteres de fuera de ASCII pueden ir en un identificador.
//
//   node herramientas/js-syntax-identificadores.mjs
//
// Las propiedades ID_Start e ID_Continue salen de las expresiones regulares de Node.
import { writeFileSync } from 'node:fs';

const tramos = (re) => {
  const lista = [];
  let inicio = -1;
  for (let c = 0x80; c <= 0x110000; c++) {
    const dentro = c < 0x110000 && !(c >= 0xd800 && c < 0xe000) && re.test(String.fromCodePoint(c));
    if (dentro && inicio < 0) inicio = c;
    if (!dentro && inicio >= 0) { lista.push([inicio, c - 1]); inicio = -1; }
  }
  return lista;
};

const tabla = (nombre, doc, lista) => {
  const celdas = lista.map(([a, b]) => `(0x${a.toString(16)}, 0x${b.toString(16)})`);
  const lineas = [];
  let linea = '   ';
  for (const celda of celdas) {
    if (linea.length + celda.length + 2 > 120) { lineas.push(linea); linea = '   '; }
    linea += ` ${celda},`;
  }
  lineas.push(linea);
  return `/// ${doc}\npub(super) static ${nombre}: [(u32, u32); ${lista.length}] = [\n${lineas.join('\n')}\n];\n`;
};

writeFileSync(new URL('../crates/js-syntax/src/lexer/identifiers.rs', import.meta.url), `//! Tramos de caracteres de fuera de ASCII que pueden ir en un identificador (Unicode ${process.versions.unicode}).
//!
//! Generado por \`herramientas/js-syntax-identificadores.mjs\`. No se edita a mano.

#[rustfmt::skip]
${tabla('ID_START', 'Los que pueden ser el primero.', tramos(/\p{ID_Start}/u))}
#[rustfmt::skip]
${tabla('ID_CONTINUE', 'Los que pueden ser cualquiera de los demás.', tramos(/\p{ID_Continue}/u))}`);
