#!/usr/bin/env node
// Pregunta a Chromium por hojas enteras y escribe en `crates/css/tests/datos`:
//
//   hojas.tsv        cada hoja de `casos/hojas.txt` y, detrás, el `cssText` de cada una de sus reglas
//   inserciones.tsv  hoja, camino hasta la regla en la que se mete otra y regla nueva, de `casos/inserciones.txt`, y lo que pasa en cada
//                    sitio: el nombre del error o cómo queda la hoja. Sin regla nueva, lo que pasa al quitar la que hay ahí
//
//   node herramientas/css_hojas.mjs
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { PRUEBAS, evaluar, guardar } from './css_dorar.mjs';

const lineas = (archivo) =>
  readFileSync(join(PRUEBAS, 'casos', archivo), 'utf8').split('\n').filter((l) => l.trim() && !l.startsWith('##'));
const casos = lineas('hojas.txt');
// Las hojas construidas con `new CSSStyleSheet()` no admiten @import: hace falta un `<style>`.
const filas = await evaluar('<!DOCTYPE html><style id=s></style>', `${JSON.stringify(casos)}.map((texto) => {
  const estilo = document.getElementById('s');
  estilo.textContent = texto;
  return [texto, ...[...estilo.sheet.cssRules].map((regla) => regla.cssText)];
})`);
guardar('hojas.tsv', filas);

const inserciones = await evaluar('<!DOCTYPE html><style id=s></style>', `${JSON.stringify(lineas('inserciones.txt'))}.map((linea) => {
  const [texto, camino, regla] = linea.split(' ⟶ '), pasos = camino ? camino.split('.') : [];
  let estilo = document.getElementById('s');
  // Con el mismo texto no se vuelve a leer: hace falta un elemento nuevo.
  const hoja = () => { const nuevo = document.createElement('style'); nuevo.id = 's'; nuevo.textContent = texto; estilo.replaceWith(nuevo); estilo = nuevo; return estilo.sheet; };
  const lista = () => pasos.reduce((padre, i) => padre.cssRules[i], hoja());
  const total = lista().cssRules.length, fila = [texto, camino, regla];
  for (let i = 0; i <= total + 1; i++) {
    const padre = lista();
    try {
      if (regla) padre.insertRule(regla, i); else padre.deleteRule(i);
      fila.push([...estilo.sheet.cssRules].map((regla) => regla.cssText).join(' ¦ '));
    } catch (e) { fila.push(e.name); }
  }
  return fila;
})`);
guardar('inserciones.tsv', inserciones);
console.log(`${filas.length} hojas, ${inserciones.length} cambios`);
