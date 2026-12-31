#!/usr/bin/env node
// Genera los datos de referencia de los selectores de `crates/css` preguntando a Chromium.
//
//   node herramientas/css_selectores.mjs
//
// Lee `crates/css/tests/casos/selectores/` y escribe en `crates/css/tests/datos/`:
//   arbol.json        los elementos de `arbol.html` en orden, cada uno con su padre (-1 si no tiene) y los estados en los que está
//   selectores.tsv    selector, cómo lo escribe Chromium (vacío si no lo acepta), a qué elementos casa (`x` si querySelectorAll
//                     lo rechaza) y su especificidad `a,b,c` si es uno solo y casa con alguien
//   anidados.tsv      selector del padre, del hijo, cómo escribe Chromium el hijo, a quién casa y su especificidad
//   sombra.json       los elementos de `sombra.html`, los de fuera y los de los árboles de sombra, con su anfitrión y su hueco
//   sombra.tsv        las hojas del documento, de `caja` y de `hoja`, y el `z-index` que le queda a cada elemento y a su `::before`
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { ARBOL, PRUEBAS, evaluar, guardar } from './css_dorar.mjs';

const CASOS = join(PRUEBAS, 'casos/selectores');
const lineas = (f) => [...new Set(readFileSync(join(CASOS, f), 'utf8').split('\n').filter((l) => l.trim() && !l.startsWith('##')))];

/** Lo que corre dentro de la página. */
const GUION = `
${ARBOL}
const todos = () => [...document.querySelectorAll('*')];
const preparar = () => { document.getElementById('c2').indeterminate = true; document.getElementById('t4').focus(); };
const arbol = () => { preparar(); return describir(todos()); };

const hoja = new CSSStyleSheet();
document.adoptedStyleSheets = [hoja];
const MARCA = '@property --m { syntax: "*"; inherits: false } ';
const marcado = (e) => getComputedStyle(e).getPropertyValue('--m');
// La especificidad no se puede preguntar, pero sí comparar: se busca la menor regla de referencia que gana escrita después.
const especificidad = (reglas, e) => {
  const gana = (a, b, c) => { hoja.replaceSync(MARCA + reglas + ' ' +
    (':not(#_)'.repeat(a) + ':not(._)'.repeat(b) + ':not(_)'.repeat(c) || '*') + '{ --m: r }'); return marcado(e) === 'r'; };
  const T = 14; let a = 0, b = 0, c = 0;
  while (!gana(a, T, T)) a++;
  while (!gana(a, b, T)) b++;
  while (!gana(a, b, c)) c++;
  return [a, b, c].join();
};
const selectores = (casos) => { preparar(); const lista = todos(); return casos.map((s) => {
  let texto = '', casan = 'x', espe = '';
  hoja.replaceSync('');
  try { hoja.insertRule(s + '\\n{}'); const r = hoja.cssRules[0]; if (r instanceof CSSStyleRule) texto = r.selectorText; } catch {}
  try { const hallados = [...document.querySelectorAll(s)]; casan = hallados.map((e) => lista.indexOf(e)).join();
    if (texto && hallados.length && !texto.includes(',') && !s.includes('&')) espe = especificidad(s + '{ --m: s }', hallados[0]); } catch {}
  return [s, texto, casan, espe];
}); };
const anidados = (casos) => { preparar(); const lista = todos(); return casos.map((s) => {
  const [padre, hijo] = s.split(' ⟶ ');
  hoja.replaceSync(MARCA + padre + ' { ' + hijo + ' { --m: s } }');
  const regla = hoja.cssRules[1]?.cssRules[0], texto = regla?.selectorText ?? '';
  const hallados = lista.filter((e) => marcado(e) === 's');
  const espe = hallados.length && !texto.includes(',') ? especificidad(padre + ' { ' + hijo + ' { --m: s } }', hallados[0]) : '';
  return [padre, hijo, texto, hallados.map((e) => lista.indexOf(e)).join(), espe];
}); };
`;

const pagina = readFileSync(join(CASOS, 'arbol.html'), 'utf8');
const preguntar = (expresion) => evaluar(pagina, `(() => { ${GUION}; return ${expresion}; })()`);

const arbol = await preguntar('arbol()');
writeFileSync(join(PRUEBAS, 'datos/arbol.json'), '[\n' + arbol.map((e) => JSON.stringify(e)).join(',\n') + '\n]\n');
const casos = lineas('casos.txt'), filas = [];
for (let i = 0; i < casos.length; i += 60) filas.push(...(await preguntar(`selectores(${JSON.stringify(casos.slice(i, i + 60))})`)));
guardar('selectores.tsv', filas);
const nidos = await preguntar(`anidados(${JSON.stringify(lineas('anidados.txt'))})`);
guardar('anidados.tsv', nidos);
// Con sombras: un selector suelto se pone en las tres hojas a la vez, con un valor en cada una para saber quién gana.
const SOMBRA = `
${ARBOL}
const todos = (raiz) => [...raiz.children].flatMap((e) => [e, ...(e.shadowRoot ? todos(e.shadowRoot) : []), ...todos(e)]);
const lista = todos(document), caja = document.getElementById('caja').shadowRoot;
// Los que no se enseñan en ningún hueco no tienen estilo.
const colocado = (e) => getComputedStyle(e).zIndex !== '';
const arbol = () => describir(lista).map((d, i) => ({ ...d, anfitrion: lista.indexOf(lista[i].getRootNode().host), hueco: lista.indexOf(lista[i].assignedSlot), colocado: colocado(lista[i]) }));
const hojas = [document, caja, caja.getElementById('hoja').shadowRoot].map((r) => (r.adoptedStyleSheets = [new CSSStyleSheet()], r.adoptedStyleSheets[0]));
const probar = (casos) => casos.map((caso) => {
  const partes = caso.includes('{') ? caso.split('⟶') : ['1', '2', '3'].map((n) => caso + ' { z-index: ' + n + ' }');
  hojas.forEach((hoja, i) => hoja.replaceSync((partes[i] ?? '').trim()));
  const valores = (pseudo) => lista.map((e, i) => [i, getComputedStyle(e, pseudo).zIndex]).filter((x) => x[1] && x[1] !== 'auto').map((x) => x.join(':')).join(' ');
  return [...hojas.map((_, i) => (partes[i] ?? '').trim()), valores(), valores('::before')];
});`;
const sombra = (expresion) => evaluar(readFileSync(join(CASOS, 'sombra.html'), 'utf8'), `(() => { ${SOMBRA}; return ${expresion}; })()`);
writeFileSync(join(PRUEBAS, 'datos/sombra.json'), '[\n' + (await sombra('arbol()')).map((e) => JSON.stringify(e)).join(',\n') + '\n]\n');
const sombras = await sombra(`probar(${JSON.stringify(lineas('sombra.txt'))})`);
guardar('sombra.tsv', sombras);

console.log(`${arbol.length} elementos, ${filas.length} selectores (${filas.filter((f) => !f[1]).length} inválidos), ${nidos.length} anidados, ${sombras.length} con sombras`);
