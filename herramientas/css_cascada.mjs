#!/usr/bin/env node
// Pregunta a Chromium qué gana en cada caso de `crates/css/tests/casos/cascada.txt`, sobre el árbol de `selectores/arbol.html`.
//
//   node herramientas/css_cascada.mjs
//
// Escribe `tests/datos/cascada.json`: una lista de
// `{ nombre, hoja, linea: [[elemento, style]], atributos: [[elemento, declaraciones]], espera: [[elemento, pseudo, propiedad, valor]] }`.
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { PRUEBAS, evaluar } from './css_dorar.mjs';

const casos = [];
for (const linea of readFileSync(join(PRUEBAS, 'casos/cascada.txt'), 'utf8').split('\n')) {
  if (!linea.trim() || linea.startsWith('##')) continue;
  if (linea.startsWith('# ')) casos.push({ nombre: linea.slice(2), hoja: '', linea: [], atributos: [], preguntas: [], visible: false });
  else if (linea === '+ a la vista') casos.at(-1).visible = true;
  else if (linea.startsWith('! ')) { const i = linea.indexOf(': '); casos.at(-1).linea.push([linea.slice(2, i), linea.slice(i + 2)]); }
  else if (linea.startsWith('~ ')) {
    const [, selector, atributos, estilo] = linea.match(/^~ (.*?): (.*?) => (.*)$/);
    casos.at(-1).atributos.push([selector, atributos.split(' ').map((a) => a.split('=')), estilo]);
  } else if (linea.startsWith('> ')) { const i = linea.lastIndexOf(': '); casos.at(-1).preguntas.push([linea.slice(2, i), linea.slice(i + 2).split(' ')]); }
  else casos.at(-1).hoja += linea + '\n';
}

const GUION = `
const todos = [...document.querySelectorAll('*')], hoja = document.createElement('style');
document.head.append(hoja);
return ${JSON.stringify(casos)}.map((caso) => {
  hoja.textContent = caso.hoja + (caso.visible ? '' : 'html { display: none !important }');
  const puestos = caso.linea.map(([selector, estilo]) => { const e = document.querySelector(selector); e.setAttribute('style', estilo); return [e, estilo]; });
  const atributos = caso.atributos.map(([selector, lista, estilo]) => {
    const e = document.querySelector(selector); lista.forEach(([n, v]) => e.setAttribute(n, v)); return [e, estilo, lista]; });
  const espera = caso.preguntas.flatMap(([selector, propiedades]) => {
    const [, quien, pseudo] = selector.match(/^(.*?)(::[a-z-]+)?$/), e = document.querySelector(quien);
    if (!e) throw new Error(caso.nombre + ': nadie casa con ' + quien);
    return propiedades.map((p) => [todos.indexOf(e), pseudo ?? '', p, getComputedStyle(e, pseudo).getPropertyValue(p)]); });
  puestos.forEach(([e]) => e.removeAttribute('style'));
  atributos.forEach(([e, , lista]) => lista.forEach(([n]) => e.removeAttribute(n)));
  const situar = (lista) => lista.map(([e, estilo]) => [todos.indexOf(e), estilo]);
  return { nombre: caso.nombre, hoja: caso.hoja, linea: situar(puestos), atributos: situar(atributos), espera };
});`;

const pagina = readFileSync(join(PRUEBAS, 'casos/selectores/arbol.html'), 'utf8');
const datos = await evaluar(pagina, `(() => { ${GUION} })()`);
writeFileSync(join(PRUEBAS, 'datos/cascada.json'), '[\n' + datos.map((d) => JSON.stringify(d)).join(',\n') + '\n]\n');
console.log(`${datos.length} casos, ${datos.reduce((n, d) => n + d.espera.length, 0)} valores`);
