#!/usr/bin/env node
// Mantiene crates/html/tests/datos/arbol/*.dat: fragmentos de HTML con el árbol que construye Chromium, en el formato de html5lib.
//
//   node herramientas/html_casos.mjs                         vuelve a preguntar a Chromium por todos y dice qué ha cambiado
//   node herramientas/html_casos.mjs anadir tablas < lista   añade a tablas.dat los de la lista que falten
//
// La lista lleva un caso por línea, con `\n`, `\r`, `\t`, `\0`, `\\` y `\uXXXX`. Puede empezar por `[td]` (el elemento sobre el que se asigna
// `innerHTML`, `[svg path]` si es de SVG) o por `[js]` (un documento con los guiones activados), y también por los dos: `[js][div]`.
//
// También escribe crates/html/tests/datos/hondos.json, sobre lo que pasa al llegar a 512 niveles: `[etiqueta, veces, final, árbol]`. Se analiza la
// etiqueta repetida y detrás el final. Del árbol, que ocuparía megas, solo se guarda lo que hay a partir de esas etiquetas, cada línea con su nivel.
//
// Y crates/html/tests/datos/modos.json: `[<!DOCTYPE …>, document.compatMode]`.
//
// Cada caso ocupa: `#data` y el HTML, `#document-fragment` y el contexto si lo tiene, `#script-on` si toca, `#document` y el árbol.
import { existsSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { arbolesDeChromium, evaluarLista } from './html_oraculo.mjs';

const CARPETA = fileURLToPath(new URL('../crates/html/tests/datos/arbol/', import.meta.url));

function leer(texto) {
  return texto.split(/(?:^|\n\n)(?=#data\n)/).filter(Boolean).map((bloque) => {
    const fin = bloque.search(/\n#(document-fragment|script-on|document)\n/), resto = bloque.slice(fin);
    const [, context] = /\n#document-fragment\n(.*)\n/.exec(resto) ?? [];
    return { data: bloque.slice(6, fin), ...(context ? { context } : {}), scripting: resto.startsWith('\n#script-on') || resto.includes('\n#script-on\n#document\n'),
      arbol: resto.slice(resto.indexOf('#document\n') + 10).replace(/\n*$/, '\n') };
  });
}
const escribir = (casos) => casos.map((c) => `#data\n${c.data}\n${c.context ? `#document-fragment\n${c.context}\n` : ''}${c.scripting ? '#script-on\n' : ''}#document\n${c.arbol || '\n'}`).join('\n');

const ESCAPES = { n: '\n', r: '\r', t: '\t', 0: '\0', '\\': '\\' };
function deLinea(linea) {
  const caso = { scripting: false };
  for (let m; (m = /^\[([a-z][^\]]*)\]/.exec(linea)); linea = linea.slice(m[0].length)) m[1] === 'js' ? (caso.scripting = true) : (caso.context = m[1]);
  return { ...caso, data: linea.replace(/\\(?:u([0-9a-f]{4})|(.))/g, (_, codigo, letra) => (codigo ? String.fromCharCode(parseInt(codigo, 16)) : ESCAPES[letra] ?? '\\' + letra)) };
}
const clave = (c) => JSON.stringify([c.data, c.context ?? '', c.scripting]);

const [, , orden, tema] = process.argv;
const temas = orden === 'anadir' ? [tema] : readdirSync(CARPETA).filter((f) => f.endsWith('.dat')).map((f) => f.slice(0, -4)).sort();
let total = 0;
for (const nombre of temas) {
  const archivo = CARPETA + nombre + '.dat';
  const casos = existsSync(archivo) ? leer(readFileSync(archivo, 'utf8')) : [];
  if (orden === 'anadir') {
    const hay = new Set(casos.map(clave));
    for (const caso of readFileSync(0, 'utf8').split('\n').filter(Boolean).map(deLinea)) {
      if (/\n#(document|script)/.test(caso.data) || !caso.data.isWellFormed()) throw new Error('no se puede guardar: ' + JSON.stringify(caso.data));
      if (!hay.has(clave(caso))) casos.push(caso), hay.add(clave(caso));
    }
  }
  const arboles = await arbolesDeChromium(casos.map(({ data, context, scripting }) => ({ data, scripting, ...(context ? { context } : {}) })));
  casos.forEach((caso, i) => {
    const [arbol] = arboles[i];
    if (caso.arbol !== undefined && caso.arbol.trimEnd() !== arbol.trimEnd()) console.log(`cambia ${nombre}: ${JSON.stringify(caso.data)}`);
    caso.arbol = arbol;
  });
  writeFileSync(archivo, escribir(casos));
  console.log(`${nombre}: ${casos.length}`);
  total += casos.length;
}
console.log(`${total} casos`);

if (orden !== 'anadir') {
  const finales = ['x', '<i>x</i>y', '<i><b><u>x</i>y', '<br>x', '<!--c-->x', '<table><tr><td>x</table>y', '<table>x', '<p>x<p>y', '<svg><g><path/>x', '<select><option>x', '<template><p>x', '<script>1</script>x'];
  const hondos = [507, 508, 509, 510, 511, 513].flatMap((veces) => finales.map((final) => ['<div>', veces, final]));
  hondos.push(['<b>', 40, '</b>x<p>y'], ['<b><p>', 300, 'x</b>y'], ['<table><tr><td>', 171, 'x</table>y'], ['<svg><desc>', 256, '<p>x']);
  const arboles = await arbolesDeChromium(hondos.map(([etiqueta, veces, final]) => ({ data: etiqueta.repeat(veces) + final, scripting: false })));
  const filas = hondos.map(([etiqueta, veces, final], i) => {
    const lineas = arboles[i][0].trimEnd().split('\n').slice(3 + veces);
    return JSON.stringify([etiqueta, veces, final, lineas.map((l) => { const [, sangria, texto] = /^\| ( *)(.*)$/.exec(l); return sangria.length / 2 + texto; }).join(' ')]);
  });
  writeFileSync(CARPETA + '../hondos.json', '[\n' + filas.join(',\n') + '\n]\n');
  console.log(`${filas.length} casos hondos`);

  const PUBLICOS = ['+//Silmaril//dtd html Pro v0r11 19970101//', '-//AS//DTD HTML 3.0 asWedit + extensions//', '-//IETF//DTD HTML 2.0//', '-//IETF//DTD HTML//', '-//Netscape Comm. Corp.//DTD HTML//', '-//SoftQuad//DTD HoTMetaL PRO 4.0::19971010::extensions to HTML 4.0//', '-//W3C//DTD HTML 3 1995-03-24//', '-//W3C//DTD HTML 3.2//', '-//W3C//DTD HTML 4.0 Frameset//', '-//W3C//DTD HTML 4.0 Transitional//',
    '-//W3C//DTD HTML 4.0//EN', '-//W3C//DTD HTML 4.01//EN', '-//W3C//DTD HTML 4.01 Transitional//EN', '-//W3C//DTD HTML 4.01 Frameset//', '-//W3C//DTD XHTML 1.0 Transitional//EN', '-//W3C//DTD XHTML 1.0 Frameset//EN', '-//W3C//DTD W3 HTML//', '-//W3O//DTD W3 HTML Strict 3.0//EN//', '-//W3O//DTD W3 HTML Strict 3.0//EN', '-/W3C/DTD HTML 4.0 Transitional/EN', 'HTML', 'html', 'HTML ', '-//WebTechs//DTD Mozilla HTML 2.0//', '-//w3c//dtd html 3.2 final//en', 'x', ''];
  const DOCTYPES = ['', '<!DOCTYPE html>', '<!DOCTYPE HTML>', '<!DOCTYPE>', '<!DOCTYPE ', '<!DOCTYPE', '<!DOCTYPE html', '<!DOCTYPE html ', '<!DOCTYPE x>', '<!DOCTYPE html x>', '<!DOCTYPE html PUBLIC>', '<!DOCTYPE html PUBLIC "', '<!DOCTYPE html PUBLIC "a', '<!DOCTYPE html PUBLIC "a"', '<!DOCTYPE html PUBLIC "a" x>', '<!DOCTYPE html PUBLIC "a" "b" x>', '<!DOCTYPE html PUBLIC "a" "b" x', '<!DOCTYPE html PUBLIC "a" "b', '<!DOCTYPE html SYSTEM>', '<!DOCTYPE html SYSTEM "a">', '<!DOCTYPE html SYSTEM "a" x>', '<!DOCTYPE html SYSTEM "a" x', '<!DOCTYPE html SYSTEM "a"', '<!DOCTYPE html SYSTEM "a>',
    '<!DOCTYPE html SYSTEM "http://www.ibm.com/data/dtd/v11/ibmxhtml1-transitional.dtd">', '<!DOCTYPE html SYSTEM "HTTP://www.ibm.com/data/dtd/v11/ibmxhtml1-transitional.DTD">', '<!--c--><!DOCTYPE html>', 'x<!DOCTYPE html>', '<?p d?><!DOCTYPE html>', ' <!DOCTYPE html>', '<html><!DOCTYPE html>', ...PUBLICOS.flatMap((p) => [`<!DOCTYPE html PUBLIC "${p}">`, `<!DOCTYPE html PUBLIC "${p}" "s">`, `<!DOCTYPE html PUBLIC "${p}" "">`])];
  const modos = await evaluarLista(`(html) => [html, new DOMParser().parseFromString(html, 'text/html').compatMode]`, DOCTYPES);
  writeFileSync(CARPETA + '../modos.json', '[\n' + modos.map((f) => JSON.stringify(f)).join(',\n') + '\n]\n');
  console.log(`${modos.length} doctypes`);
}
