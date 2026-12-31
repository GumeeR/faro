#!/usr/bin/env node
// Pregunta a Chromium por las animaciones y las transiciones de `crates/css/tests/casos/`.
//
//   node herramientas/css_animaciones.mjs
//
// Escribe en `tests/datos/`:
// - `animaciones.tsv`: propiedad, desde, hasta, valor sobre el que se anima (vacío si no lo hay), cómo se compone con él y lo que vale en
//   cada uno de los momentos de `MOMENTOS`, que se salen del intervalo para ver si se pasa de largo.
// - `transiciones.tsv`: los estilos por los que pasa un elemento y, por cada cambio, las transiciones que tiene después, separadas por
//   ` | `: propiedad, lo que dura, lo que espera (en milisegundos) y lo que vale al empezar, a un cuarto y justo antes de llegar.
// - `tiempos.tsv`: espera, duración, repeticiones, dirección y relleno de una animación, el instante en segundos, y en él el progreso
//   (vacío si no tiene efecto) y la repetición.
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { PRUEBAS, evaluar, guardar } from './css_dorar.mjs';

const MOMENTOS = [-0.5, 0.25, 0.5, 0.75, 1.5];
const casos = [];
let propiedades = [];
for (const linea of readFileSync(join(PRUEBAS, 'casos/animaciones.txt'), 'utf8').split('\n')) {
  if (!linea.trim() || linea.startsWith('##')) continue;
  const cabecera = /^\[([-a-z\s]+)\]$/.exec(linea);
  if (cabecera) { propiedades = cabecera[1].split(/\s+/); continue; }
  const [camino, final = ''] = linea.split(' | '), [desde, hasta] = camino.split(' → ');
  const base = final.replace(/^\+ /, ''), modo = !final ? 'replace' : base === final ? 'add' : 'accumulate';
  for (const p of propiedades) casos.push([p, desde, hasta, base, modo]);
}

const PAGINA = `<!DOCTYPE html><html lang="es"><head><style>
@property --numero { syntax: "<number>"; inherits: false; initial-value: 0 }
@property --largo { syntax: "<length>"; inherits: false; initial-value: 0px }
@property --color { syntax: "<color>"; inherits: false; initial-value: black }
#p { font-size: 20px; color: rgb(10, 20, 30); line-height: 30px } #t { display: none }
</style></head><body><div id="p"><div id="t"></div></div></body></html>`;

// El ritmo va de -1 a 2, así que el momento m cae en (m + 1) / 3.
const GUION = `
const t = document.getElementById('t'), momentos = ${JSON.stringify(MOMENTOS)};
return ${JSON.stringify(casos)}.map(([p, desde, hasta, base, modo]) => {
  t.style.cssText = ''; if (base) t.style.setProperty(p, base);
  const clave = p.startsWith('--') ? p : p.replace(/^-webkit/, 'webkit').replace(/-([a-z])/g, (_, c) => c.toUpperCase());
  const a = t.animate([{ [clave]: desde }, { [clave]: hasta }], { duration: 3000, fill: 'both', easing: 'linear(-1, 2)', composite: modo });
  a.pause();
  const valores = momentos.map((m) => { a.currentTime = (m + 1) * 1000; return getComputedStyle(t).getPropertyValue(p); });
  a.cancel();
  return [p, desde, hasta, base, modo, ...valores];
});`;
const filas = await evaluar(PAGINA, `(() => { ${GUION} })()`);
guardar('animaciones.tsv', filas);
console.log(`${filas.length} animaciones`);

// ---------------------------------------------------------------------------------------------- transiciones

const caminos = readFileSync(join(PRUEBAS, 'casos/transiciones.txt'), 'utf8').split('\n')
  .filter((linea) => linea.trim() && !linea.startsWith('##')).map((linea) => linea.split(' => '));
const GUION_TRANSICIONES = `
const t = document.getElementById('t'); t.style.display = 'block';
const redondo = (n) => Math.round(n * 1000) / 1000;
return ${JSON.stringify(caminos)}.map((pasos) => {
  t.style.cssText = 'display: block; transition: none'; t.getAnimations().forEach((a) => a.cancel());
  t.style.cssText = 'display: block; ' + pasos[0]; getComputedStyle(t).width;
  const despues = [];
  for (const paso of pasos.slice(1)) {
    if (/^\\d+$/.test(paso)) { t.getAnimations().forEach((a) => { a.currentTime = Number(paso); }); continue; }
    t.style.cssText = 'display: block; ' + paso; getComputedStyle(t).width;
    const vivas = t.getAnimations();
    vivas.forEach((a) => a.pause());
    const filas = vivas.map((a) => {
      const { duration, delay } = a.effect.getTiming(), ahora = a.currentTime, p = a.transitionProperty;
      const en = (parte) => { a.currentTime = delay + duration * parte; return getComputedStyle(t).getPropertyValue(p); };
      const valores = [en(0), en(0.25), en(0.999)];
      a.currentTime = Math.max(ahora, 0);
      return [p, redondo(duration), redondo(delay), ...valores].join(' ');
    });
    despues.push(filas.sort().join(' | '));
  }
  return [pasos.join(' => '), ...despues];
});`;
guardar('transiciones.tsv', await evaluar(PAGINA, `(() => { ${GUION_TRANSICIONES} })()`));
console.log(`${caminos.length} transiciones`);

// ---------------------------------------------------------------------------------------------- tiempos

const tiempos = [];
for (const delay of [0, 1, -1.5]) for (const duration of [0, 2]) for (const iterations of [0, 1, 2.5, 3, null]) {
  for (const direction of ['normal', 'reverse', 'alternate', 'alternate-reverse']) for (const fill of ['none', 'forwards', 'backwards', 'both']) {
    for (const t of [0, 0.5, 1, 2, 2.5, 3, 5, 6, 7, 100]) tiempos.push([delay, duration, iterations, direction, fill, t]);
  }
}
const GUION_TIEMPOS = `
return ${JSON.stringify(tiempos)}.map(([delay, duration, iterations, direction, fill, t]) => {
  const effect = new KeyframeEffect(null, null, { delay: delay * 1000, duration: duration * 1000, iterations: iterations ?? Infinity, direction, fill });
  const a = new Animation(effect); a.pause(); a.currentTime = t * 1000;
  const { progress, currentIteration } = effect.getComputedTiming();
  return [delay, duration, iterations ?? 'infinite', direction, fill, t, progress === null ? '' : Math.round(progress * 1e6) / 1e6, currentIteration ?? ''].map(String);
});`;
guardar('tiempos.tsv', await evaluar(PAGINA, `(() => { ${GUION_TIEMPOS} })()`));
console.log(`${tiempos.length} instantes`);
