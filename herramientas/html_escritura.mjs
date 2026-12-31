#!/usr/bin/env node
// Escribe crates/html/tests/datos/escritura.json: páginas cuyos guiones escriben con `document.write` y cambian el árbol mientras se analiza.
//
//   node herramientas/html_escritura.mjs [--casos 250] [--semilla 1]
//
// Los guiones solo llaman a `x([[orden, …]…])`, que la prueba de Rust también sabe ejecutar:
//   ["w", texto]        document.write(texto)
//   ["r"]               se escribe a sí mismo otra vez
//   ["v"]               apunta el documento como está en ese momento
//   ["q", nombre]       quita del árbol el último elemento con ese nombre
//   ["m", nombre, otro] mueve el último de un nombre dentro del último de otro
//   ["h", nombre, html] innerHTML
// Cada fila es `[página, [lo apuntado…], árbol final]`.
import { writeFileSync } from 'node:fs';
import { evaluarLista } from './html_oraculo.mjs';

const opciones = { casos: 250, semilla: 1 };
for (let i = 2; i < process.argv.length; i += 2) opciones[process.argv[i].slice(2)] = Number(process.argv[i + 1]);

const guion = (...ordenes) => `<script>x(${JSON.stringify(ordenes).replaceAll('</', '<\\/').replaceAll('<!--', '<\\u0021--')})</script>`;
const w = (t) => ['w', t], v = ['v'];
const A_MANO = [
  'a' + guion(w('b')) + 'c',
  'a' + guion(w('b'), v, w('c'), v) + 'd',
  guion(w('<b'), v, w('>x')) + 'y</b>z',
  guion(w('<b')) + ' a=1>x',
  guion(w('<!--')) + 'x-->y',
  guion(w('<!--'), v, w('x'), v, w('-->'), v) + 'y',
  guion(w('&am')) + 'p;x',
  guion(w('&amp'), v) + ';x',
  guion(w('&#6'), w('5'), v) + ';x',
  guion(w('<scr'), w('ipt>x([["w","1"]])</scr'), v, w('ipt>2'), v) + '3',
  guion(w('a' + guion(w('b' + guion(w('c'), v) + 'd'), v) + 'e'), v) + 'f',
  guion(w('a' + guion(w('b')) + 'c' + guion(w('d')) + 'e'), v),
  guion(w('<textarea>'), v) + '\nx</textarea>y',
  guion(w('<pre>\n'), v) + '\nx',
  guion(w('<pre>')) + '\nx',
  guion(w('a\r'), w('\nb')) + '\nc',
  guion(w('<table>'), v, w('x'), v, w('<tr>'), v) + 'y<td>z',
  '<table>' + guion(w('<tr><td>a')) + 'b</table>c',
  '<table>a' + guion(v, w('b')) + 'c<tr>',
  '<title>a</title>' + guion(w('<title>b')) + 'c</title>d',
  '<head>' + guion(w('<p>a'), v) + '<title>b</title>',
  '<head></head>' + guion(w('a'), v) + 'b',
  '<body>' + guion(w('</body></html>'), v) + 'a',
  '<svg>' + guion(w('<g>'), v) + '<path/>',
  '<svg><script>x([["w","<g>"],["v"]])</script><path/></svg>a',
  '<svg><script/>a',
  '<template>' + guion(w('a')) + '</template>b',
  '<noscript>' + guion(w('a')) + '</noscript>b',
  '<b>a' + guion(['q', 'b'], v) + 'c<p>d',
  '<b><p>a' + guion(['q', 'p']) + 'b</b>c',
  '<div>a' + guion(['q', 'body'], v) + 'b<p>c',
  '<div>a' + guion(['q', 'html'], v) + 'b<p>c',
  '<div><p>' + guion(['m', 'div', 'head']) + 'a</div>b',
  '<table><tr><td>' + guion(['q', 'table']) + 'a</table>b',
  '<table>' + guion(['q', 'table']) + 'a<tr><td>b</table>c',
  '<table><tr>' + guion(['m', 'table', 'head']) + 'a<td>b',
  '<b>1<i>2' + guion(['h', 'b', 'x']) + '3</b>4',
  '<ul><li>' + guion(['h', 'ul', '<li>z']) + '<li>b',
  '<form>' + guion(['q', 'form']) + '<input></form><form>',
  '<select><option>' + guion(['q', 'select']) + 'a<option>b</select>c',
  '<p>' + guion(['m', 'body', 'p'], v) + 'a',
  '<head>' + guion(['q', 'head']) + '<title>a</title></head><title>b</title>c',
  guion(['r']) + 'a',
  'a' + guion(v, ['r']) + 'b',
  guion(w('<div>'), ['r'], w('</div>')) + 'fin',
  '<frameset>' + guion(w('<frame>')) + '</frameset>',
  guion(w('<frameset><frame>'), v) + 'x',
  guion(w('<plaintext>')) + '</plaintext>a',
  guion(w('<style>a'), v) + '</style>b',
  guion(w('\0'), w('<p>\0a')) + 'b',
  guion(w('')) + 'a',
  guion(w('<b>'), w(''), w('</b>'), v),
  '<a href="' + '"></a>' + guion(w('<a href="'), v, w('x'), v) + 'y">z',
  guion(w('<![CDATA['), v) + 'a]]>b',
  '<svg>' + guion(w('<![CDATA['), v) + 'a]]>b',
  guion(w('</'), v, w('p>')) + 'a',
  guion(w('<'), v) + 'b>a',
  guion(w('<'), v) + ' b',
  '<!DOCTYPE html>' + guion(w('<!DOCTYPE x>'), v),
  guion(w('<html a=1><body b=2>'), v) + 'x',
];

let s = opciones.semilla * 104729 >>> 0;
const azar = () => { s = (s + 0x6d2b79f5) >>> 0; let t = Math.imul(s ^ (s >>> 15), 1 | s); t ^= t + Math.imul(t ^ (t >>> 7), 61 | t); return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
const uno = (l) => l[Math.floor(azar() * l.length)], hasta = (n) => Math.floor(azar() * n);
const NOMBRES = ['b', 'i', 'p', 'div', 'table', 'tr', 'td', 'li', 'ul', 'a', 'span', 'form', 'select', 'option', 'body', 'head'];
const ROTOS = ['<', '</', '<b', '<p a="', '">', '<!--', '-->', '<!-', '-', '&', '&am', 'p;', '&#', '65', ';', '\r', '\n', '\0', ' a=1', '>', '/>', "'", '<title>', '</title>', '<textarea>', '</textarea>', '<style>', '</style>', '<svg>', '</svg>', '<![CDATA[', ']]>', '<template>', '</template>'];
const pieza = (hondo) => {
  const c = azar();
  if (c < 0.3) return `<${uno(NOMBRES)}>`;
  if (c < 0.45) return `</${uno(NOMBRES)}>`;
  if (c < 0.6) return uno(['x', 'y ', ' ', 'zz']);
  if (c < 0.75 || hondo > 2) return uno(ROTOS);
  return guion(...Array.from({ length: 1 + hasta(4) }, () => orden(hondo + 1)));
};
const orden = (hondo) => {
  const c = azar();
  if (c < 0.7) return w(Array.from({ length: hasta(5) }, () => pieza(hondo)).join(''));
  if (c < 0.8) return v;
  if (c < 0.9) return ['q', uno(NOMBRES)];
  if (c < 0.97) return ['m', uno(NOMBRES), uno(NOMBRES)];
  return ['h', uno(NOMBRES), 'n<b>m'];
};
const paginas = [...A_MANO, ...Array.from({ length: opciones.casos }, () => Array.from({ length: 2 + hasta(9) }, () => pieza(0)).join(''))];

const EJECUTAR = `(html) => {
  const marco = document.createElement('iframe'); document.body.append(marco);
  const d = marco.contentDocument, registro = [];
  const ultimo = (nombre) => [...d.querySelectorAll(nombre)].at(-1);
  const ORDENES = {
    w: (t) => d.write(t),
    r: () => { const t = d.currentScript.text; d.write('<script>' + t + '</' + 'script>'); },
    v: () => registro.push(volcar(d.childNodes)),
    q: (n) => ultimo(n)?.remove(),
    m: (n, otro) => { const e = ultimo(n); try { if (e) ultimo(otro)?.append(e); } catch { /* no cabe */ } },
    h: (n, t) => { const e = ultimo(n); if (e) e.innerHTML = t; },
  };
  d.open();
  marco.contentWindow.x = (ordenes) => { for (const [o, ...a] of ordenes) { if (o === 'r') { if (registro.push('r') > 60) return; } ORDENES[o](...a); } };
  d.write(html); d.close();
  const arbol = volcar(d.childNodes);
  marco.remove();
  return [html, registro, arbol];
}`;
const filas = await evaluarLista(EJECUTAR, paginas, 100);
writeFileSync(new URL('../crates/html/tests/datos/escritura.json', import.meta.url), '[\n' + filas.map((f) => JSON.stringify(f)).join(',\n') + '\n]\n');
console.log(`${filas.length} páginas`);
