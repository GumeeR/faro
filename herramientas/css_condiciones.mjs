#!/usr/bin/env node
// Genera los datos de referencia de las condiciones de `crates/css` preguntando a Chromium.
//
//   node herramientas/css_condiciones.mjs
//
// Escribe en `crates/css/tests/datos/`:
//   medios.tsv     lista de consultas de medios, cómo la escribe Chromium y si se cumple en una ventana de 800x600
//   soporte.tsv    condición de `@supports` y lo que contesta `CSS.supports(condición)`
//   contenedores.tsv  condición de `@container`, cómo la escribe Chromium (vacío si no la acepta) y si se cumple para un elemento que
//                     está en `medio`, `cerca` y `lejos`, y para otro que está en `vertical` y `lejos`
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { PRUEBAS, evaluar, guardar } from './css_dorar.mjs';

const lineas = (f) => [...new Set(readFileSync(join(PRUEBAS, 'casos', f), 'utf8').split('\n').filter((l) => l.trim() && !l.startsWith('##')))];
const preguntar = (funcion, casos) => evaluar('<!DOCTYPE html>', `${JSON.stringify(casos)}.map(${funcion})`);

const medios = await preguntar('(q) => { const m = matchMedia(q); return [q, m.media, m.matches ? "sí" : "no"]; }', lineas('medios.txt'));
guardar('medios.tsv', medios);
const soporte = await preguntar('(c) => [c, CSS.supports(c) ? "sí" : "no"]', lineas('soporte.txt'));
guardar('soporte.tsv', soporte);

// `tests/chromium/condiciones.rs` tiene estos mismos contenedores.
const CONTENEDORES = `<!DOCTYPE html><style id=s></style>
<div style="container: lejos / size; width: 500px; height: 100px; font-size: 10px; --tema: noche; --vacia:; --n: 1; --dos: a b; --lista: 1, 2; --texto: 'x'; --medida: 10px; --color: red">
  <div style="container: cerca lejana / inline-size; width: 300px; height: 200px; font-size: 20px; --n: 3">
    <div style="container-name: medio; --otro-tema: noche"><p id=t></p></div>
  </div>
  <div style="container-type: inline-size; writing-mode: vertical-rl; width: 300px; height: 150px"><p id=v></p></div>
</div>`;
const REGISTRO = '@property --medida { syntax: "<length>"; inherits: true; initial-value: 0px } @property --color { syntax: "<color>"; inherits: true; initial-value: blue } ';
const contenedores = await evaluar(CONTENEDORES, `${JSON.stringify(lineas('contenedores.txt'))}.map((c) => {
  const s = document.getElementById('s'); s.textContent = ${JSON.stringify(REGISTRO)} + '@container ' + c + ' { p { z-index: 1 } }';
  const regla = s.sheet.cssRules[2], si = (id) => getComputedStyle(document.getElementById(id)).zIndex === '1' ? 'sí' : 'no';
  return [c, regla?.cssText.slice(11).split(' {\\n')[0] ?? '', si('t'), si('v')];
})`);
guardar('contenedores.tsv', contenedores);
console.log(`${medios.length} listas de medios, ${soporte.length} condiciones de @supports, ${contenedores.length} de @container`);
