#!/usr/bin/env node
// Compara la maquetación con la de Chromium en páginas hechas al azar, y reduce cada una que no sale igual a lo imprescindible.
//
//   node herramientas/layout-azar.mjs buscar TEMA [semilla] [cuántas]    prueba páginas nuevas y enseña las que fallan, ya reducidas
//   node herramientas/layout-azar.mjs guardar TEMA [semilla] [cuántas]   las escribe en crates/layout/tests/azar/TEMA.json, para `cargo test`
//   node herramientas/layout-azar.mjs ver 'HTML' […]                     compara las páginas que se le dan
//
// Opciones: --reducir N, cuántos fallos distintos se reducen (6). Lo que compara de verdad es `crates/layout/examples/comparar.rs`; `COMPARAR` (una lista en JSON) dice cómo se
// ejecuta, si no es con Cargo.
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { GEOMETRIA } from './oraculo-geometria.mjs';

const RAIZ = join(dirname(fileURLToPath(import.meta.url)), '..');
const ESTADO = process.env.ORACULO_ESTADO ?? join(tmpdir(), 'faro-oraculo.json');
const COMPARAR = process.env.COMPARAR ? JSON.parse(process.env.COMPARAR) : ['cargo', 'run', '-q', '-p', 'faro-layout', '--example', 'comparar', '--'];
const ANCHO = 400, ALTO = 300;
const FUENTE = pathToFileURL(join(RAIZ, 'recursos/fuentes/faro-cuadros.ttf')).href;
const CARA = `@font-face{font-family:Cuadros;src:url("${FUENTE}");font-weight:1 1000}`;
const BASE = 'body{margin:0;font:10px/1 Cuadros;font-synthesis:none}';
/** Lo que va delante de cada caso para que sea una página entera. La fuente la pone quien la abre. */
const ANTES = `<!DOCTYPE html><style>${BASE}</style><body>`;

// ------------------------------------------------------------------ azar que se puede repetir

function azar(semilla) {
  let s = semilla >>> 0;
  const r = () => { s = (s + 0x6D2B79F5) | 0; let t = Math.imul(s ^ (s >>> 15), 1 | s);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
  r.entre = (a, b) => a + Math.floor(r() * (b - a + 1));
  r.de = (lista) => lista[Math.floor(r() * lista.length)];
  r.si = (p) => r() < p;
  /** `quizas(0.3, [...])`: uno de la lista con esa probabilidad, y si no, nada. */
  r.quizas = (p, lista) => (r.si(p) ? r.de(lista) : undefined);
  return r;
}

/** Un elemento: `estilo` es un objeto de propiedades, y las que no tienen valor no se escriben. */
function el(tag, estilo = {}, dentro = '', atributos = '') {
  const s = Object.entries(estilo).filter(([, v]) => v !== undefined && v !== false && v !== '').map(([k, v]) => `${k}:${v}`).join(';');
  const abre = `<${tag}${atributos ? ' ' + atributos : ''}${s ? ` style="${s}"` : ''}>`;
  return SIN_CIERRE.has(tag) ? abre : `${abre}${Array.isArray(dentro) ? dentro.join('') : dentro}</${tag}>`;
}
const SIN_CIERRE = new Set(['br', 'img', 'wbr', 'col', 'hr', 'input']);
const veces = (n, f) => Array.from({ length: n }, (_, i) => f(i));

// ------------------------------------------------------------------ piezas

const PALABRAS = ['a', 'bb', 'ccc', 'dddd', 'il', 'mm', 'xx', 'p', 'É', 'ab-cd', 'eeeee', 'f,', 'ggg.'];
const texto = (r, max = 6) => veces(r.entre(1, max), () => r.de(PALABRAS)).join(' ');
const ANCHOS = ['50px', '120px', '200px', '30%', '50%', '100%', '130%', '7.3px', '0', 'auto'];
const ALTOS = ['10px', '30px', '55.5px', '80px', '50%', '0', 'auto'];
const MARGENES = ['5px', '10px', '20px', '-5px', '-15px', '0 10px', '10px 0', '5px auto', '3px 7px 11px 13px', '10%', '0 auto 0 0', 'auto', '7.5px'];
const RELLENOS = ['5px', '10px 0', '0 8px', '1px 2px 3px 4px', '5%', '3.3px'];
const BORDES = ['1px solid', '3px solid', '0 solid', '2.5px solid'];
const LIMITES = ['20px', '60px', '150px', '25%', '80%'];

/** Medidas de una caja cualquiera. */
function caja(r, p = 0.3) {
  return {
    width: r.quizas(p, ANCHOS), height: r.quizas(p, ALTOS), margin: r.quizas(p, MARGENES), padding: r.quizas(p * 0.7, RELLENOS),
    border: r.quizas(p * 0.7, BORDES), 'box-sizing': r.quizas(p * 0.3, ['border-box']),
    'min-width': r.quizas(p * 0.25, LIMITES), 'max-width': r.quizas(p * 0.25, LIMITES),
    'min-height': r.quizas(p * 0.25, LIMITES), 'max-height': r.quizas(p * 0.25, LIMITES),
  };
}
const lienzo = (r, estilo = {}) => {
  const [w, h] = r.de([[60, 40], [30, 30], [20, 50], [100, 10]]);
  return el('canvas', estilo, '', `width=${w} height=${h}`);
};

// ------------------------------------------------------------------ temas

const TEMAS = {
  /** Cajas de bloque: anchos, altos, márgenes que se juntan. */
  bloques(r, hondura = 3) {
    return veces(r.entre(1, 3), () => {
      const estilo = { ...caja(r, 0.35), overflow: r.quizas(0.08, ['hidden', 'auto', 'scroll', 'clip', 'hidden visible']),
        display: r.quizas(0.1, ['flow-root', 'inline-block', 'none', 'contents', 'inline']) };
      const dentro = hondura && r.si(0.65) ? TEMAS.bloques(r, hondura - 1) : r.si(0.6) ? texto(r) : '';
      return el('div', estilo, dentro);
    }).join('');
  },

  /** Flotantes, lo que los rodea y `clear`. */
  flotantes(r, hondura = 2) {
    return veces(r.entre(2, 5), () => {
      const flota = r.si(0.45);
      const estilo = { ...caja(r, flota ? 0.45 : 0.2), float: flota && r.de(['left', 'right']), clear: r.quizas(0.2, ['left', 'right', 'both']),
        overflow: r.quizas(0.1, ['hidden', 'auto']), display: r.quizas(0.08, ['flow-root', 'inline-block', 'table', 'flex']) };
      if (!flota && r.si(0.25)) return texto(r, 8) + ' ';
      return el(r.si(0.85) ? 'div' : 'span', estilo, hondura && r.si(0.35) ? TEMAS.flotantes(r, hondura - 1) : r.si(0.7) ? texto(r, 5) : '');
    }).join('');
  },

  /** Líneas de texto con cajas dentro. */
  lineas(r) {
    const trozo = (hondura) => {
      if (r.si(0.4)) return texto(r, 5) + r.de(['', ' ', '  ', '\n', '&nbsp;', '&shy;', '<br>', '<wbr>', '\t']);
      if (r.si(0.15)) return lienzo(r, { margin: r.quizas(0.3, MARGENES), 'vertical-align': r.quizas(0.6, ALINEACIONES), padding: r.quizas(0.2, RELLENOS) });
      const comun = { 'vertical-align': r.quizas(0.3, ALINEACIONES), 'font-size': r.quizas(0.25, ['20px', '7px', '15px', '150%', '0']),
        'line-height': r.quizas(0.25, ['2', '15px', 'normal', '0', '30px', '0.7']), padding: r.quizas(0.25, RELLENOS), border: r.quizas(0.2, BORDES),
        margin: r.quizas(0.25, MARGENES), 'white-space': r.quizas(0.12, BLANCOS), 'letter-spacing': r.quizas(0.07, ['2px', '-1px']),
        'word-spacing': r.quizas(0.07, ['5px', '-3px']) };
      if (r.si(0.2)) return el('span', { ...comun, display: r.de(['inline-block', 'inline-block', 'inline-flex', 'inline-table']), width: r.quizas(0.4, ANCHOS), height: r.quizas(0.3, ALTOS), overflow: r.quizas(0.15, ['hidden']) },
        veces(r.entre(0, 2), () => trozo(0)).join(''));
      return el('span', { ...comun, position: r.quizas(0.05, ['relative']), top: r.quizas(0.05, ['3px']) }, hondura ? veces(r.entre(1, 3), () => trozo(hondura - 1)).join(r.de(['', ' '])) : texto(r, 3));
    };
    return veces(r.entre(1, 2), () => el('div', { width: r.de(['80px', '120px', '205px', '100%', '33.3px']), 'text-align': r.quizas(0.4, ['center', 'right', 'justify', 'end', 'start', 'left']),
      'text-indent': r.quizas(0.12, ['10px', '-10px', '20%']), 'white-space': r.quizas(0.2, BLANCOS), 'line-height': r.quizas(0.3, ['1.5', '14px', 'normal', '8px', '1.23']),
      'overflow-wrap': r.quizas(0.12, ['break-word', 'anywhere']), 'word-break': r.quizas(0.08, ['break-all', 'break-word']), padding: r.quizas(0.15, RELLENOS),
      'tab-size': r.quizas(0.05, ['4', '30px']), 'text-align-last': r.quizas(0.05, ['center', 'justify']), 'font-size': r.quizas(0.15, ['15px', '7px', '12.5px']),
      overflow: r.quizas(0.08, ['hidden', 'auto']), 'text-overflow': r.quizas(0.08, ['ellipsis']) },
      veces(r.entre(1, 5), () => trozo(2)).join(r.de(['', ' ', ' '])))).join('');
  },

  /** `position` en todas sus formas. */
  posicion(r, hondura = 2) {
    const lado = () => r.quizas(0.45, ['0', '10px', '-5px', '25%', 'auto', '40px']);
    return veces(r.entre(1, 4), () => {
      if (r.si(0.15)) return texto(r, 4) + ' ';
      const position = r.de(['static', 'relative', 'absolute', 'absolute', 'absolute', 'fixed', 'relative']);
      const estilo = { ...caja(r, 0.3), position, left: lado(), top: lado(), right: lado(), bottom: lado(), display: r.quizas(0.15, ['inline', 'inline-block', 'flex', 'none', 'block', 'table']),
        'z-index': r.quizas(0.1, ['1', '-1', '0']), overflow: r.quizas(0.1, ['hidden', 'auto']), float: r.quizas(0.06, ['left']) };
      const dentro = hondura && r.si(0.55) ? TEMAS.posicion(r, hondura - 1) : r.si(0.6) ? texto(r, 4) : '';
      return r.si(0.08) ? lienzo(r, estilo) : el(r.si(0.8) ? 'div' : 'span', estilo, dentro);
    }).join('');
  },

  /** Contenedores flexibles. */
  flex(r, hondura = 1) {
    const cosa = () => ({ 'align-self': r.quizas(0.15, ALINEAR), order: r.quizas(0.08, ['1', '-1']) });
    return el('div', { ...caja(r, 0.25), width: r.quizas(0.6, ['100px', '200px', '330px', '50%', 'auto', '61.7px']), height: r.quizas(0.4, ['50px', '100px', '150px', '50%']), display: r.si(0.92) ? 'flex' : 'inline-flex',
      'flex-direction': r.quizas(0.5, ['column', 'row', 'row-reverse', 'column-reverse', 'column']), 'flex-wrap': r.quizas(0.4, ['wrap', 'wrap', 'wrap-reverse', 'nowrap']),
      'justify-content': r.quizas(0.4, REPARTIR), 'align-items': r.quizas(0.4, ALINEAR), 'align-content': r.quizas(0.3, REPARTIR), gap: r.quizas(0.25, ['5px', '10px 3px', '10%', '0 7px']),
      direction: r.quizas(0.05, ['rtl']) },
      veces(r.entre(1, 5), () => {
        if (r.si(0.08)) return texto(r, 3);
        const estilo = { ...caja(r, 0.25), flex: r.quizas(0.4, ['1', '2 1 0', 'none', '1 1 50px', '0 1 100px', '1 0 auto', '0.3', '1 1 30%', '0 5 80px']), ...cosa(),
          'flex-shrink': r.quizas(0.1, ['0', '3']), 'flex-basis': r.quizas(0.12, ['40px', '50%', 'content', 'auto', '0', 'max-content']), overflow: r.quizas(0.07, ['hidden', 'auto']),
          position: r.quizas(0.05, ['absolute', 'relative']), 'aspect-ratio': r.quizas(0.05, ['2', '1/2']) };
        if (r.si(0.12)) return lienzo(r, estilo);
        if (hondura && r.si(0.15)) return TEMAS.flex(r, hondura - 1);
        return el('div', estilo, r.si(0.75) ? texto(r, 4) : hondura && r.si(0.5) ? el('div', caja(r, 0.4), texto(r, 2)) : '');
      }));
  },

  /** Rejillas. */
  grid(r, hondura = 1) {
    const pista = () => r.de(['50px', '1fr', '2fr', 'auto', 'auto', 'min-content', 'max-content', 'minmax(20px,1fr)', 'minmax(auto,60px)', 'fit-content(70px)', '20%', '0.4fr', 'minmax(min-content,2fr)', 'minmax(0,1fr)', '33.3px']);
    const pistas = () => r.si(0.12) ? `repeat(${r.de(['auto-fill', 'auto-fit'])},${r.de(['50px', 'minmax(60px,1fr)', '70px 20px'])})` : r.si(0.15) ? `repeat(${r.entre(2, 3)},${pista()})` : veces(r.entre(1, 4), pista).join(' ');
    const sitio = () => r.quizas(0.2, ['1', '2', '-1', 'span 2', '2/4', '1/-1', '3', '1/span 2', '-2/-1', '5']);
    return el('div', { ...caja(r, 0.2), display: r.si(0.93) ? 'grid' : 'inline-grid', width: r.quizas(0.6, ['100px', '200px', '333px', '50%']), height: r.quizas(0.35, ['60px', '100px', '151px']),
      'grid-template-columns': r.quizas(0.8, [pistas()]), 'grid-template-rows': r.quizas(0.4, [pistas()]), gap: r.quizas(0.35, ['5px', '10px 3px', '10%', '7.7px']),
      'grid-auto-flow': r.quizas(0.25, ['column', 'dense', 'row', 'column dense']), 'grid-auto-rows': r.quizas(0.2, [pista(), '20px 10px']), 'grid-auto-columns': r.quizas(0.15, [pista()]),
      'justify-items': r.quizas(0.2, ALINEAR), 'align-items': r.quizas(0.25, ALINEAR), 'justify-content': r.quizas(0.25, REPARTIR), 'align-content': r.quizas(0.25, REPARTIR), direction: r.quizas(0.04, ['rtl']) },
      veces(r.entre(1, 6), () => {
        if (r.si(0.06)) return texto(r, 3);
        const estilo = { ...caja(r, 0.2), 'grid-column': sitio(), 'grid-row': sitio(), 'justify-self': r.quizas(0.12, ALINEAR), 'align-self': r.quizas(0.12, ALINEAR), order: r.quizas(0.05, ['1', '-1']),
          overflow: r.quizas(0.06, ['hidden', 'auto']), position: r.quizas(0.05, ['absolute', 'relative']), 'aspect-ratio': r.quizas(0.05, ['2', '1/2']) };
        if (r.si(0.1)) return lienzo(r, estilo);
        if (hondura && r.si(0.1)) return TEMAS.grid(r, hondura - 1);
        return el('div', estilo, r.si(0.8) ? texto(r, 4) : '');
      }));
  },

  /** Tablas. */
  tablas(r) {
    const celda = () => el(r.si(0.9) ? 'td' : 'th', { ...caja(r, 0.15), padding: r.quizas(0.5, ['0', '3px', '5px 2px']), border: r.quizas(0.25, ['1px solid', '4px solid', '2px double', '3px hidden']),
      'vertical-align': r.quizas(0.25, ['top', 'middle', 'bottom', 'baseline']), 'white-space': r.quizas(0.06, ['nowrap']), 'font-size': r.quizas(0.1, ['20px']) },
      r.si(0.85) ? texto(r, 4) : r.si(0.4) ? lienzo(r) : '', [r.si(0.15) && `colspan=${r.entre(2, 3)}`, r.si(0.12) && `rowspan=${r.entre(2, 3)}`].filter(Boolean).join(' '));
    const fila = () => el('tr', { height: r.quizas(0.12, ['30px', '50px', '20%']) }, veces(r.entre(1, 4), celda));
    const partes = [];
    if (r.si(0.12)) partes.push(el('caption', { 'caption-side': r.quizas(0.4, ['bottom']), margin: r.quizas(0.2, ['5px']) }, texto(r, 4)));
    if (r.si(0.15)) partes.push(veces(r.entre(1, 3), () => el('col', { width: r.quizas(0.7, ['40px', '30%', '100px']) }, '', r.si(0.2) ? 'span=2' : '')).join(''));
    if (r.si(0.15)) partes.push(el('thead', {}, fila()));
    partes.push(r.si(0.2) ? veces(2, () => el('tbody', { height: r.quizas(0.15, ['60px']) }, veces(r.entre(1, 2), fila))).join('') : veces(r.entre(1, 3), fila).join(''));
    if (r.si(0.1)) partes.push(el('tfoot', {}, fila()));
    return el('table', { width: r.quizas(0.45, ['100px', '200px', '100%', '50%', '350px', '10px']), height: r.quizas(0.15, ['100px', '150px']), 'border-collapse': r.quizas(0.35, ['collapse']),
      'border-spacing': r.quizas(0.3, ['0', '5px', '3px 8px']), 'table-layout': r.quizas(0.15, ['fixed']), margin: r.quizas(0.2, MARGENES), padding: r.quizas(0.15, RELLENOS), border: r.quizas(0.3, ['1px solid', '5px solid', '3px solid']),
      'box-sizing': r.quizas(0.05, ['content-box']), direction: r.quizas(0.04, ['rtl']) }, partes);
  },

  /** Texto y bloques repartidos en columnas. */
  columnas(r) {
    const parte = (h) => r.si(0.35) ? texto(r, 12) + ' ' : el('div', { ...caja(r, 0.2), 'break-inside': r.quizas(0.15, ['avoid']), 'break-before': r.quizas(0.05, ['column', 'avoid']), 'break-after': r.quizas(0.05, ['column', 'avoid']),
      'column-span': h && r.quizas(0.08, ['all']), orphans: r.quizas(0.05, ['1', '3']), widows: r.quizas(0.05, ['1', '3']) }, r.si(0.8) ? texto(r, 15) : '');
    return el('div', { width: r.de(['200px', '330px', '151px', 'auto']), height: r.quizas(0.25, ['50px', '100px', '33px']), columns: r.de(['2', '3', '60px', '2 50px', '100px', '4']), 'column-gap': r.quizas(0.5, ['10px', '0', '7.3px', '5%']),
      'column-fill': r.quizas(0.15, ['auto']), padding: r.quizas(0.15, RELLENOS), border: r.quizas(0.15, BORDES), direction: r.quizas(0.05, ['rtl']) }, veces(r.entre(1, 5), parte));
  },

  /** Medidas que salen del contenido, proporciones y elementos con medidas propias. */
  intrinseco(r, hondura = 2) {
    const M = ['min-content', 'max-content', 'fit-content', 'auto', '50%', '80px', 'fit-content', 'calc(100% - 20px)', 'min(50%, 90px)', '-webkit-fill-available'];
    return veces(r.entre(1, 3), () => {
      const estilo = { ...caja(r, 0.12), width: r.quizas(0.6, M), height: r.quizas(0.35, [...ALTOS, 'min-content', 'max-content']), 'min-width': r.quizas(0.15, M), 'max-width': r.quizas(0.15, M), 'aspect-ratio': r.quizas(0.25, ['2', '1/2', 'auto 3', '16/9', 'auto']),
        display: r.quizas(0.3, ['inline-block', 'flex', 'table', 'flow-root', 'grid', 'inline-flex']), float: r.quizas(0.12, ['left']), position: r.quizas(0.08, ['absolute']) };
      if (r.si(0.3)) return lienzo(r, { ...estilo, 'min-height': r.quizas(0.2, LIMITES), 'max-height': r.quizas(0.2, LIMITES), 'object-fit': r.quizas(0.1, ['contain']) });
      return el('div', estilo, hondura && r.si(0.5) ? TEMAS.intrinseco(r, hondura - 1) : texto(r, 5));
    }).join('');
  },

  /** Quién tapa a quién: `z-index`, transformaciones y opacidad. */
  apilamiento(r, hondura = 3) {
    return veces(r.entre(1, 4), () => el(r.si(0.85) ? 'div' : 'span', { width: r.de(['60px', '120px', '180px', '90%']), height: r.de(['30px', '60px', '90px']), margin: r.quizas(0.4, ['-20px', '-10px 10px', '5px', '-30px 0 0 20px']),
      position: r.quizas(0.5, ['relative', 'absolute', 'fixed', 'relative', 'sticky']), left: r.quizas(0.3, ['10px', '-10px', '40px']), top: r.quizas(0.3, ['10px', '-20px', '30px']), 'z-index': r.quizas(0.35, ['1', '-1', '0', '2', '10']),
      opacity: r.quizas(0.12, ['0.5']), transform: r.quizas(0.15, ['translate(10px,5px)', 'rotate(30deg)', 'scale(1.5)', 'rotate(45deg) translateX(20px)', 'skewX(20deg)', 'none', 'translate(50%,-50%)', 'perspective(100px) rotateY(40deg)']),
      'transform-origin': r.quizas(0.08, ['0 0', 'right bottom', '20% 30px']), overflow: r.quizas(0.12, ['hidden', 'clip', 'auto']), float: r.quizas(0.1, ['left', 'right']), display: r.quizas(0.12, ['inline-block', 'flex', 'inline', 'grid']),
      'border-radius': r.quizas(0.1, ['50%', '20px', '10px 40px']), 'pointer-events': r.quizas(0.05, ['none']), visibility: r.quizas(0.05, ['hidden']), isolation: r.quizas(0.04, ['isolate']), filter: r.quizas(0.04, ['blur(1px)']),
      'clip-path': r.quizas(0.05, ['circle(20px)', 'inset(5px 10px)', 'polygon(0 0,100% 0,50% 100%)']), padding: r.quizas(0.1, RELLENOS), border: r.quizas(0.15, BORDES) },
      hondura && r.si(0.55) ? TEMAS.apilamiento(r, hondura - 1) : r.si(0.4) ? texto(r, 4) : '')).join('');
  },

  /** De derecha a izquierda, y mezclado. */
  sentidos(r) {
    const HEBREO = ['אבג', 'דה', 'ו', 'זחט', 'שלום'];
    const t = () => veces(r.entre(1, 5), () => r.de([...HEBREO, ...HEBREO, ...PALABRAS, '12', '3.5', '(a)', '!'])).join(' ');
    const parte = (h) => r.si(0.45) ? t() + ' ' : el(r.de(['span', 'span', 'bdi', 'bdo']), { direction: r.quizas(0.3, ['rtl', 'ltr']), 'unicode-bidi': r.quizas(0.3, ['embed', 'isolate', 'bidi-override', 'plaintext', 'isolate-override']), padding: r.quizas(0.3, ['0 5px', '0 0 0 7px', '2px']),
      border: r.quizas(0.2, BORDES), margin: r.quizas(0.2, ['0 5px', '0 0 0 9px']), display: r.quizas(0.1, ['inline-block']) }, h ? veces(r.entre(1, 2), () => parte(h - 1)) : t(), r.si(0.3) ? `dir=${r.de(['rtl', 'ltr', 'auto'])}` : '');
    return veces(r.entre(1, 2), () => el('div', { direction: r.quizas(0.6, ['rtl', 'ltr']), width: r.de(['100px', '200px', 'auto', '61px']), 'text-align': r.quizas(0.3, ['left', 'right', 'center', 'start', 'end', 'justify']), padding: r.quizas(0.15, RELLENOS),
      'text-indent': r.quizas(0.1, ['10px']), 'white-space': r.quizas(0.1, BLANCOS), overflow: r.quizas(0.08, ['auto', 'hidden']) }, veces(r.entre(1, 4), () => parte(1)))).join('');
  },

  /** Listas y lo que numera. */
  listas(r) {
    const item = (h) => el('li', { 'list-style-type': r.quizas(0.25, ['decimal', 'none', 'square', 'lower-roman', '"- "', 'upper-alpha']), 'list-style-position': r.quizas(0.3, ['inside']), padding: r.quizas(0.15, RELLENOS), margin: r.quizas(0.15, MARGENES), display: r.quizas(0.05, ['block']) },
      h && r.si(0.3) ? texto(r, 2) + lista(h - 1) : r.si(0.8) ? texto(r, 6) : r.si(0.5) ? el('div', caja(r, 0.3), texto(r, 2)) : '', r.si(0.1) ? 'value=9' : '');
    const lista = (h) => el(r.de(['ul', 'ol']), { ...caja(r, 0.1), padding: r.quizas(0.2, ['0', '0 30px']), direction: r.quizas(0.06, ['rtl']) }, veces(r.entre(1, 4), () => item(h)));
    return lista(1);
  },

  /** Todo dentro de todo. */
  mezcla(r, hondura = 3) {
    const D = ['block', 'block', 'flex', 'grid', 'inline-block', 'table', 'inline', 'flow-root', 'inline-flex', 'table-cell', 'list-item', 'inline-grid'];
    return veces(r.entre(1, 3), () => {
      const display = r.de(D);
      const estilo = { ...caja(r, 0.18), display, position: r.quizas(0.12, ['relative', 'absolute', 'sticky']), float: r.quizas(0.08, ['left', 'right']), overflow: r.quizas(0.1, ['hidden', 'auto']), top: r.quizas(0.08, ['5px', '0']),
        'flex-direction': display.endsWith('flex') && r.quizas(0.4, ['column']), 'flex-wrap': display.endsWith('flex') && r.quizas(0.3, ['wrap']), 'align-items': r.quizas(0.08, ALINEAR), 'justify-content': r.quizas(0.08, REPARTIR), flex: r.quizas(0.1, ['1', 'none']),
        'grid-template-columns': display.endsWith('grid') && r.quizas(0.7, ['1fr 1fr', 'auto 50px', 'repeat(3,min-content)']), gap: r.quizas(0.08, ['5px']), 'text-align': r.quizas(0.08, ['center', 'right']), 'vertical-align': r.quizas(0.08, ALINEACIONES), 'line-height': r.quizas(0.06, ['1.5', '20px']) };
      const dentro = hondura && r.si(0.7) ? TEMAS.mezcla(r, hondura - 1) : r.si(0.8) ? texto(r, 5) : lienzo(r);
      return el(r.si(0.85) ? 'div' : 'span', estilo, dentro) + (r.si(0.1) ? ' ' + texto(r, 2) : '');
    }).join('');
  },
};
const ALINEACIONES = ['top', 'bottom', 'middle', 'super', 'sub', '5px', '-3px', '50%', 'text-top', 'text-bottom', 'baseline'];
const BLANCOS = ['nowrap', 'pre', 'pre-wrap', 'pre-line', 'normal', 'break-spaces'];
const ALINEAR = ['start', 'end', 'center', 'stretch', 'baseline', 'flex-start', 'flex-end', 'normal', 'last baseline'];
const REPARTIR = ['start', 'end', 'center', 'space-between', 'space-around', 'space-evenly', 'stretch', 'flex-end', 'normal'];

// ------------------------------------------------------------------ preguntar a los dos

let puerto;
function despertar() {
  execFileSync(process.execPath, [join(RAIZ, 'herramientas/oraculo.mjs'), 'evaluar', '-', '1'], { input: '' });
  return JSON.parse(readFileSync(ESTADO, 'utf8')).puerto;
}
async function chromium(casos) {
  if (!puerto) {
    puerto = despertar();
    const dir = mkdtempSync(join(tmpdir(), 'faro-azar-'));
    pagina = join(dir, 'pagina.html');
    writeFileSync(pagina, '<!DOCTYPE html><meta charset=utf-8><body>');
  }
  // Un solo marco para todos: cambiar su contenido cuesta mucho menos que abrir otro, y la fuente ya está leída.
  const expresion = `(async () => {
    const f = document.createElement('iframe'); f.style.cssText = 'width:${ANCHO}px;height:${ALTO}px;border:0';
    const listo = new Promise((ok) => { f.onload = ok; });
    f.srcdoc = ${JSON.stringify(`<!DOCTYPE html><meta charset=utf-8><style>${CARA}</style><style>${BASE}</style><body>a`)};
    document.body.append(f); await listo;
    const w = f.contentWindow, d = w.document; await d.fonts.load('10px Cuadros');
    if (!d.fonts.check('10px Cuadros')) throw new Error('no se ha cargado la fuente');
    const out = [];
    for (const html of ${JSON.stringify(casos)}) {
      d.body.innerHTML = html; w.scrollTo(0, 0);
      out.push(w.eval(${JSON.stringify(GEOMETRIA)}));
    }
    return out; })()`;
  const preguntar = async () => (await fetch(`http://127.0.0.1:${puerto}/`, { method: 'POST', headers: { connection: 'close' }, body: JSON.stringify({ url: pathToFileURL(pagina).href, expresion }) })).json();
  // Si se ha cerrado por ocioso, una orden cualquiera lo vuelve a arrancar.
  const r = await preguntar().catch(() => { puerto = despertar(); return preguntar(); });
  if (r.error) throw new Error(r.error);
  return r.valor;
}
let pagina;

/** Las diferencias de cada página, o nada si sale igual. */
async function comparar(casos) {
  const geometrias = [], reloj = [performance.now()];
  for (let i = 0; i < casos.length; i += 400) geometrias.push(...(await chromium(casos.slice(i, i + 400))));
  const archivo = join(dirname(pagina), 'casos.json');
  writeFileSync(archivo, JSON.stringify({ antes: ANTES, casos: casos.map((html, i) => ({ html, geometria: geometrias[i] })) }));
  reloj.push(performance.now());
  const [orden, ...resto] = COMPARAR;
  const salida = execFileSync(orden, [...resto, archivo], { cwd: RAIZ, encoding: 'utf8', maxBuffer: 1 << 28 });
  reloj.push(performance.now());
  if (process.env.RELOJ) console.error(`${casos.length} páginas: Chromium ${Math.round(reloj[1] - reloj[0])} ms, Faro ${Math.round(reloj[2] - reloj[1])} ms`);
  const out = casos.map(() => null);
  let vistas = -1;
  for (const l of salida.split('\n')) if (l.startsWith('[')) { const [i, d] = JSON.parse(l); d ? (out[i] = d) : (vistas = i); }
  if (vistas !== casos.length) throw new Error(`solo se han comparado ${vistas} de ${casos.length} páginas:\n${salida.slice(-500)}`);
  return { diferencias: out, geometrias };
}

// ------------------------------------------------------------------ reducir

/** Todas las maneras de quitar una sola cosa de una página: un elemento, una propiedad, un atributo o un texto. */
function reducciones(html) {
  const out = new Set();
  const abre = /<(\w+)((?:\s+[-\w]+(?:=(?:"[^"]*"|[^\s">]+))?)*)>/g;
  for (let m; (m = abre.exec(html));) {
    const [todo, tag, atributos] = m, i = m.index, fin = i + todo.length;
    if (SIN_CIERRE.has(tag)) out.add(html.slice(0, i) + html.slice(fin));
    else {
      let hondo = 1, j = fin; const par = new RegExp(`<(/?)${tag}\\b[^>]*>`, 'g'); par.lastIndex = fin;
      for (let c; hondo && (c = par.exec(html));) { hondo += c[1] ? -1 : 1; j = par.lastIndex; }
      const cierre = html.lastIndexOf('</', j - 1);
      out.add(html.slice(0, i) + html.slice(j));
      out.add(html.slice(0, i) + html.slice(fin, cierre) + html.slice(j));
      if (cierre > fin) out.add(html.slice(0, fin) + html.slice(cierre));
    }
    const s = /style="([^"]*)"/.exec(atributos);
    if (s) {
      const partes = s[1].split(';');
      for (let k = 0; k < partes.length; k++) {
        const quedan = partes.filter((_, n) => n !== k).join(';');
        out.add(html.slice(0, i) + todo.replace(s[0], quedan ? `style="${quedan}"` : '').replace(/ >/, '>') + html.slice(fin));
        const simple = partes[k].replace(/-?[\d.]+(px|%)/g, (v, u) => (u === '%' ? '50%' : v.startsWith('-') ? '-10px' : '10px'));
        if (simple !== partes[k]) out.add(html.slice(0, i) + todo.replace(partes[k], simple) + html.slice(fin));
      }
    }
    for (const a of atributos.matchAll(/\s(?!style)[-\w]+=(?:"[^"]*"|[^\s">]+)/g)) if (tag !== 'canvas') out.add(html.slice(0, i) + todo.replace(a[0], '') + html.slice(fin));
  }
  for (const m of html.matchAll(/(^|>)([^<>]+)(?=<|$)/g)) {
    const i = m.index + m[1].length, t = m[2], antes = html.slice(0, i), despues = html.slice(i + t.length);
    out.add(antes + despues);
    const p = t.split(' ');
    if (p.length > 1) { out.add(antes + p.slice(1).join(' ') + despues); out.add(antes + p.slice(0, -1).join(' ') + despues); }
    if (t.length > 1 && t.trim() !== 'a') out.add(antes + 'a' + despues);
  }
  out.delete(html);
  return [...out];
}

/** Se quita todo lo que se pueda mientras siga sin salir igual. En cada vuelta se prueban todas las maneras a la vez. */
async function reducir(html) {
  let mejor = html, diferencias;
  for (let vuelta = 0; vuelta < 40; vuelta++) {
    const lista = reducciones(mejor).slice(0, 400);
    const r = (await comparar(lista)).diferencias;
    const fallan = lista.map((h, i) => [h, r[i]]).filter(([, d]) => d && !d[0].startsWith('pánico') === !(diferencias?.[0] ?? '').startsWith('pánico'));
    if (!fallan.length) break;
    [mejor, diferencias] = fallan.reduce((a, b) => (b[0].length < a[0].length ? b : a));
    if (mejor.length >= 1e6) break;
  }
  return [mejor, diferencias ?? (await comparar([mejor])).diferencias[0] ?? []];
}

// ------------------------------------------------------------------ órdenes

const pos = [], op = { reducir: 6 };
for (let i = 2; i < process.argv.length; i++) { const m = /^--(\w+)$/.exec(process.argv[i]); m ? (op[m[1]] = Number(process.argv[++i])) : pos.push(process.argv[i]); }
const [orden, tema, semilla = 1, cuantas = 300] = pos;
const enseñar = (html, d) => { console.log(`\n${html}`); d.slice(0, 5).forEach((l) => console.log(`    ${l}`)); };
if (orden === 'ver') {
  const lista = pos.slice(1), { diferencias } = await comparar(lista);
  lista.forEach((h, i) => enseñar(h, diferencias[i] ?? ['igual']));
} else if (TEMAS[tema] && (orden === 'buscar' || orden === 'guardar')) {
  const casos = veces(Number(cuantas), (i) => TEMAS[tema](azar(Number(semilla) * 100003 + i)));
  const { diferencias, geometrias } = await comparar(casos);
  const mal = casos.map((h, i) => [h, diferencias[i]]).filter(([, d]) => d).sort((a, b) => a[0].length - b[0].length);
  console.log(`${tema}: ${casos.length - mal.length} de ${casos.length} iguales (${((1 - mal.length / casos.length) * 100).toFixed(1)} %)`);
  if (orden === 'guardar') {
    const dir = join(RAIZ, 'crates/layout/tests/azar'); mkdirSync(dir, { recursive: true });
    const filas = casos.map((html, i) => JSON.stringify({ html, geometria: geometrias[i] }));
    writeFileSync(join(dir, `${tema}.json`), `{"antes":${JSON.stringify(ANTES)},"casos":[\n${filas.join(',\n')}\n]}\n`);
  } else {
    const vistos = new Set();
    // Se reparten: los más cortos suelen ser variantes de un mismo fallo.
    const n = op.reducir, elegidos = mal.length <= n ? mal : veces(n, (i) => mal[Math.floor((i * mal.length) / n)]);
    for (const [h] of elegidos) { const [m, d] = await reducir(h); if (!vistos.has(m)) { vistos.add(m); enseñar(m, d); } }
  }
} else {
  console.error(`uso: layout-azar.mjs {buscar|guardar} {${Object.keys(TEMAS).join('|')}} [semilla] [cuántas]`);
  process.exitCode = 2;
}
