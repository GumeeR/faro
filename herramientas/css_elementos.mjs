#!/usr/bin/env node
// Pregunta a Chromium qué estilo le da a cada elemento de HTML, para comparar `crates/css/src/ua.css` y `quirks.css` con sus hojas.
//
//   node herramientas/css_elementos.mjs
//
// Lee `tests/casos/elementos.html` y escribe en `crates/css/tests/datos/`:
//   elementos.json    el árbol, como `arbol.json`
//   elementos.tsv     por cada elemento o pseudoelemento (`posición` o `posición::nombre`), las propiedades en las que se aparta de la
//                     referencia, que es un elemento desconocido. La primera fila son todas las de la referencia.
//   elementos-quirks.tsv   lo mismo sin `<!DOCTYPE>`, solo con lo que cambia
//   elementos-oscuros.tsv  lo mismo con `color-scheme: dark` en la raíz, solo con lo que cambia
//   ajustes.tsv    qué queda cuando la página pone una declaración en todos los elementos: las declaraciones, la propiedad por la que se
//                  pregunta, lo que vale casi siempre y, con ` ¦ ` en medio, los sitios en los que vale otra cosa (`posición: valor`)
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { ARBOL, PRUEBAS, evaluar, guardar, leerCasos } from './css_dorar.mjs';

/** Los que se crean sueltos, uno detrás de otro: aquí caben los que el analizador de HTML no deja poner en cualquier sitio. */
const SUELTOS = `a abbr acronym address applet area article aside audio b base basefont bdi bdo bgsound big blink blockquote body br button canvas
caption center cite code col colgroup command content data datalist dd del details dfn dialog dir div dl dt em embed fencedframe fieldset
figcaption figure font footer form frame frameset h1 h2 h3 h4 h5 h6 head header hgroup hr i iframe image img input ins isindex kbd
keygen label layer legend li link listing main map mark marquee menu menuitem meta meter multicol nav nextid nobr noembed noframes nolayer
noscript object ol optgroup option output p param picture plaintext portal pre progress q rb rbc rp rt rtc ruby s samp script search section
select selectedcontent shadow slot small source spacer span strike strong style sub summary sup table tbody td template textarea tfoot th
thead time title tr track tt u ul var video wbr xmp`.split(/\s+/);

const PSEUDOS = `const pseudos = (e) => [e.matches('li, summary') && '::marker', e.localName === 'dialog' && '::backdrop', e.localName === 'q' && '::before',
  e.localName === 'q' && '::after', e.matches('input[placeholder], textarea[placeholder]') && '::placeholder',
  e.matches('input[type=file]') && '::file-selector-button', e.localName === 'details' && '::details-content'].filter(Boolean);`;

const GUION = `
const oculto = document.getElementById('todo');
for (const nombre of ${JSON.stringify(SUELTOS)}) oculto.append(document.createElement(nombre));
const referencia = document.createElement('x-nada'); oculto.append(referencia);
document.querySelector('.modal').showModal();
document.querySelector('[popover].visible').showPopover();
const leer = (e, pseudo) => { const cs = getComputedStyle(e, pseudo); return [...cs].map((p) => [p, cs.getPropertyValue(p)]); };
const base = leer(referencia), valores = new Map(base);
const texto = (lista) => lista.map(([p, v]) => p + ': ' + v).join(' ¦ ');
const lista = [...document.querySelectorAll('*')], filas = [['referencia', texto(base)]];
${PSEUDOS}
lista.forEach((e, i) => { for (const pseudo of [undefined, ...pseudos(e)])
  filas.push([i + (pseudo ?? ''), texto(leer(e, pseudo).filter(([p, v]) => valores.get(p) !== v))]); });
`;

/** Pone cada línea de declaraciones en todo lo que hay en la página, o solo en la raíz, y pregunta qué queda de ellas en cada sitio. */
const AJUSTES = `
const SELECTOR = ['', '::marker', '::backdrop', '::before', '::after', '::placeholder', '::file-selector-button', '::details-content']
  .map((pseudo) => '#todo *' + pseudo).join(', ');
const declaraciones = ${JSON.stringify(readFileSync(join(PRUEBAS, 'casos/ajustes.txt'), 'utf8').split('\n').filter((l) => l && !l.startsWith('##')))};
// Y de cada propiedad, el primer valor de los casos que haga algo y que valga lo mismo en todas partes.
const estilo = referencia.style, calculado = getComputedStyle(referencia), vistas = new Set();
for (const [p, v] of ${JSON.stringify(leerCasos())}) {
  if (vistas.has(p) || /%|\\d(em|ex|ch|ic|cap|lh)\\b|current|canvas|text|er$|[a-z]\\(/i.test(v) || CSS.supports('width', v) && CSS.supports('color', v)) continue;
  estilo.cssText = ''; const antes = calculado.getPropertyValue(p); estilo.setProperty(p, v);
  if (estilo.length === 1 && estilo[0] === p && calculado.getPropertyValue(p) !== antes) { vistas.add(p); declaraciones.push(p + ': ' + v); }
}
estilo.cssText = '';
const hoja = document.createElement('style'); document.head.append(hoja);
const sitios = lista.flatMap((e, i) => oculto.contains(e) && e !== oculto && e.namespaceURI === document.body.namespaceURI
  ? [undefined, ...pseudos(e)].map((pseudo) => [i + (pseudo ?? ''), getComputedStyle(e, pseudo)]) : []);
const ajustes = declaraciones.flatMap((texto) => {
  const enRaiz = texto.startsWith('^ '), css = enRaiz ? texto.slice(2) : texto;
  hoja.textContent = (enRaiz ? ':root' : SELECTOR) + '{' + css + '}';
  const nombres = css.split('; ').map((d) => d.split(':')[0]);
  return (enRaiz ? nombres : nombres.slice(-1)).map((p) => {
    const cuantos = new Map(), valores = sitios.map(([, cs]) => cs.getPropertyValue(p));
    for (const v of valores) cuantos.set(v, (cuantos.get(v) ?? 0) + 1);
    const comun = [...cuantos].sort((a, b) => b[1] - a[1])[0][0];
    return [texto, p, comun, sitios.flatMap(([sitio], i) => valores[i] === comun ? [] : [sitio + ': ' + valores[i]]).join(' ¦ ')];
  });
});
`;

const cuerpo = readFileSync(join(PRUEBAS, 'casos/elementos.html'), 'utf8').replace(/<!--.*?-->/gs, '').replaceAll('\n', '');
const pagina = (inicio) => `${inicio}<head><title>x</title></head><body><div id="todo" hidden>${cuerpo}</div></body></html>`;
const preguntar = (inicio, que) => evaluar(pagina(inicio), `(() => { ${GUION}; ${ARBOL}; return ${que}; })()`);
const CORRIENTE = '<!DOCTYPE html><html lang="es">';

const arbol = await preguntar(CORRIENTE, 'describir(lista)');
writeFileSync(join(PRUEBAS, 'datos/elementos.json'), '[\n' + arbol.map((e) => JSON.stringify(e)).join(',\n') + '\n]\n');
const filas = await preguntar(CORRIENTE, 'filas');
guardar('elementos.tsv', filas);
const conocidas = new Map(filas);
for (const [archivo, inicio] of [
  ['elementos-quirks.tsv', '<html lang="es">'],
  ['elementos-oscuros.tsv', '<!DOCTYPE html><html lang="es" style="color-scheme: dark">'],
]) guardar(archivo, (await preguntar(inicio, 'filas')).filter(([clave, valor]) => conocidas.get(clave) !== valor));
const ajustes = await preguntar(CORRIENTE, `(() => { ${AJUSTES}; return ajustes; })()`);
guardar('ajustes.tsv', ajustes);
console.log(`${arbol.length} elementos, ${filas.length} filas, ${ajustes.length} ajustes`);
