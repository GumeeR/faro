#!/usr/bin/env node
// Escribe crates/dom/tests/datos/validez.json: qué nombres acepta Chromium en cada función del DOM que recibe uno.
//
//   node herramientas/dom_validez.mjs
//
// Cada caso es [función, espacio de nombres, nombre, resultado]. El resultado es `prefijo|nombre local`, o `!` y el error.
import { writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { evaluar } from './html_oraculo.mjs';

const NOMBRES = ['a', 'A', 'aB', '', ' ', 'a b', ' a', 'a ', 'a\tb', 'a\nb', 'a\fb', 'a\rb', 'a\0b', 'a\vb', 'a\u00a0b', 'a/', 'a/b', '/', 'a>', '>', '<', 'a<', '<a', 'a=', '=', '=a', 'a"b', '"a', "'", 'a&b',
  '1', '1a', '-', '-a', '.a', '_', '_a', '_<', '_1-.:b', '_é', 'é', 'éa<', '\u00d7', '\u00d7a', '·a', '😀', 'a😀', '\u037e', ':', ':a', 'a:', 'a:b', 'a:b:c', 'a::b', '::', ':a:b', 'a:1', '1:a', '-:a', 'a b:c', 'a<:b', 'a=:b', 'a:b=', 'a:b<', 'a/:b', 'a:/b',
  'xml', 'xml:a', 'XML:a', 'xmlns', 'xmlns:a', 'XMLNS', 'xmlns:xmlns', 'a:xmlns', 'xml:lang', 'xlink:href', 'İ', 'K', '{', '[a]', '@click', '#', '$a', '%', '(a)', '*', '+', ',', ';', '?', 'a?', '!', '\\', '^', '`', '|', '~', '\x7f', '\x80', '\x01'];
const ESPACIOS = ['', 'urn:x', 'http://www.w3.org/1999/xhtml', 'http://www.w3.org/XML/1998/namespace', 'http://www.w3.org/2000/xmlns/'];

const casos = [];
for (const n of NOMBRES) {
  for (const f of ['createElement', 'setAttribute', 'createDocumentType']) casos.push([f, '', n]);
  for (const f of ['createElementNS', 'setAttributeNS']) for (const e of ESPACIOS) casos.push([f, e, n]);
}
const resultados = await evaluar(`${JSON.stringify(casos)}.map(([f, e, n]) => {
  const de = (x) => (x.prefix ?? '') + '|' + x.localName;
  try {
    if (f === 'createElement') return de(document.createElement(n));
    if (f === 'createElementNS') return de(document.createElementNS(e, n));
    if (f === 'createDocumentType') return '|' + document.implementation.createDocumentType(n, '', '').name;
    const d = document.createElement('div');
    f === 'setAttribute' ? d.setAttribute(n, '') : d.setAttributeNS(e, n, '');
    return de(d.attributes[0]);
  } catch (x) { return '!' + x.name + ': ' + x.message.replace(/^Failed to execute '\\w+' on '\\w+': /, ''); }
})`);
const destino = join(dirname(fileURLToPath(import.meta.url)), '../crates/dom/tests/datos/validez.json');
writeFileSync(destino, '[\n' + casos.map((c, i) => JSON.stringify([...c, resultados[i]])).join(',\n') + '\n]\n');
console.log(`${casos.length} casos en ${destino}`);
