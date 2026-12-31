#!/usr/bin/env node
// Escribe crates/html/tests/datos/serializar.json: cómo escribe Chromium, en HTML y en XML, árboles creados con guiones.
//
//   node herramientas/html_serializar.mjs [--casos 400] [--semilla 1]
//
// Un analizador nunca crearía estos árboles: espacios de nombres sin declarar, prefijos que chocan, `xmlns` que mienten, texto dentro de `<br>`.
// Cada caso es `[nodo, outerHTML, XMLSerializer]`, y un nodo es un texto, `['comentario', datos]`, `['pi', destino, datos]` o
// `[espacio, nombre, [[espacio, nombre, valor]…], [hijo…]]`.
import { writeFileSync } from 'node:fs';
import { evaluar } from './html_oraculo.mjs';

const opciones = { casos: 400, semilla: 1 };
for (let i = 2; i < process.argv.length; i += 2) opciones[process.argv[i].slice(2)] = Number(process.argv[i + 1]);

let s = opciones.semilla * 7919 >>> 0;
const azar = () => { s = (s + 0x6d2b79f5) >>> 0; let t = Math.imul(s ^ (s >>> 15), 1 | s); t ^= t + Math.imul(t ^ (t >>> 7), 61 | t); return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
const uno = (l) => l[Math.floor(azar() * l.length)];
const si = (p) => azar() < p;

const XML = 'http://www.w3.org/XML/1998/namespace', XMLNS = 'http://www.w3.org/2000/xmlns/', XLINK = 'http://www.w3.org/1999/xlink';
const ESPACIOS = ['', 'http://www.w3.org/1999/xhtml', 'http://www.w3.org/2000/svg', 'http://www.w3.org/1998/Math/MathML', 'urn:x', 'urn:x', 'urn:y', 'urn:y', XLINK];
const PREFIJOS = ['', '', 'p', 'q', 'ns1', 'ns2', 'xlink'];
const NOMBRES = ['a', 'b', 'br', 'p', 'style', 'script', 'noscript', 'textarea', 'pre', 'title', 'g', 'svg', 'input', 'plaintext', 'menuitem', 'Foo'];
const TEXTOS = ['x', '<b>&amp;"\'', '\u00a0', '\n\ny', ' ', '\t\r\n', '-->', ']]>', 'ñ😀'];

function atributo() {
  const caso = azar();
  if (caso < 0.35) return ['', uno(['a', 'b', 'xmlns:w', 'xlink:href', 'title']), uno(TEXTOS)];
  if (caso < 0.5) return [XMLNS, 'xmlns', uno(ESPACIOS)];
  if (caso < 0.75) return [XMLNS, 'xmlns:' + uno(PREFIJOS.slice(2)), uno(ESPACIOS.slice(1))];
  if (caso < 0.8) return [XML, uno(['xml:lang', 'lang', 'p:space']), 'es'];
  const prefijo = uno(PREFIJOS);
  return [uno(ESPACIOS.slice(1)), (prefijo && prefijo + ':') + uno(['a', 'b', 'c']), uno(TEXTOS)];
}

function nodo(hondura) {
  if (hondura > 0 && si(0.25)) return si(0.75) ? uno(TEXTOS) : si(0.6) ? ['comentario', uno(TEXTOS.slice(0, 6))] : ['pi', 'faro', uno(['', 'a b', 'c>'])];
  const espacio = uno(ESPACIOS), prefijo = espacio ? uno(PREFIJOS) : '';
  const atributos = Array.from({ length: Math.floor(azar() * 5) }, atributo);
  const hijos = Array.from({ length: hondura > 3 ? 0 : Math.floor(azar() * 4) }, () => nodo(hondura + 1));
  return [espacio, (prefijo && prefijo + ':') + uno(NOMBRES), atributos, hijos];
}

const casos = Array.from({ length: opciones.casos }, () => nodo(0));
const CREAR = `const crear = (n) => {
  if (typeof n === 'string') return document.createTextNode(n);
  if (n[0] === 'comentario') return document.createComment(n[1]);
  if (n[0] === 'pi') return document.createProcessingInstruction(n[1], n[2]);
  const e = document.createElementNS(n[0], n[1]);
  for (const [espacio, nombre, valor] of n[2]) espacio ? e.setAttributeNS(espacio, nombre, valor) : e.setAttribute(nombre, valor);
  e.append(...n[3].map(crear));
  return e;
};`;
const salida = [];
for (let i = 0; i < casos.length; i += 500) {
  const lote = casos.slice(i, i + 500);
  const r = await evaluar(`(() => { ${CREAR} return ${JSON.stringify(lote)}.map((n) => { const e = crear(n); return [e.outerHTML, new XMLSerializer().serializeToString(e)]; }); })()`);
  lote.forEach((n, j) => salida.push([n, ...r[j]]));
}
writeFileSync(new URL('../crates/html/tests/datos/serializar.json', import.meta.url), '[\n' + salida.map((x) => JSON.stringify(x)).join(',\n') + '\n]\n');
console.log(`${salida.length} casos`);
