#!/usr/bin/env node
// Genera los datos de referencia de `crates/css/tests/datos/` preguntando a Chromium.
//
//   node herramientas/css_dorar.mjs declaraciones    casos/NN-*.txt  → datos/declaraciones.tsv
//   node herramientas/css_dorar.mjs bloques          casos/bloques.txt: cambios seguidos sobre un mismo bloque → datos/bloques.tsv
//   node herramientas/css_dorar.mjs cajas            los mismos casos, para lo que depende del tamaño del elemento → datos/cajas.tsv
//   node herramientas/css_dorar.mjs quirks           casos/quirks.txt en modo de compatibilidad → datos/quirks.tsv
//   node herramientas/css_dorar.mjs atributos-svg    casos/atributos-svg.txt en un `rect` → datos/atributos-svg.tsv
//   node herramientas/css_dorar.mjs pseudoelementos  qué propiedades aceptan `::first-line` y otros → datos/pseudoelementos.tsv
//   node herramientas/css_dorar.mjs colores-viejos   casos/colores-viejos.txt en `<font color>` → datos/colores-viejos.tsv
//   node herramientas/css_dorar.mjs ver FILTRO       enseña lo que contesta Chromium a los casos cuya propiedad contiene FILTRO
//
// Formato de los casos: una cabecera `[prop prop …]` y debajo un valor por línea, que se prueba en todas ellas.
// `##` empieza un comentario. Cada línea del resultado lleva, separados por tabuladores:
//   propiedad, valor, cssText (vacío si Chromium lo rechaza), valor calculado y, en las abreviadas, `larga: valor` con ` ¦ ` en medio.
// Las de `bloques.tsv`: los pasos, el cssText que queda, lo que se lee de cada propiedad nombrada y lo que vale calculada. Un paso es
// `propiedad: valor`, `! propiedad: valor` si es con prioridad o `quitar propiedad`, y entre uno y otro va ` ¦ `.
// Las de `cajas.tsv`: propiedad, valor y lo que da `getComputedStyle` en un elemento que mide 120 × 80 con sus bordes.
// Las de `quirks.tsv` y `atributos-svg.tsv`: propiedad, valor y lo calculado, vacío si queda como si no se hubiera puesto nada.
// Las de `pseudoelementos.tsv` llevan delante el pseudoelemento.
import { execFileSync } from 'node:child_process';
import { readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const RAIZ = join(dirname(fileURLToPath(import.meta.url)), '..');
export const PRUEBAS = join(RAIZ, 'crates/css/tests');
const ESTADO = process.env.ORACULO_ESTADO ?? join(tmpdir(), 'faro-oraculo.json');

/** Página de prueba: el elemento no genera caja, así `getComputedStyle` da el valor calculado y no el usado. */
const PAGINA = `<!DOCTYPE html><html lang="es"><head><style>
#p{font-size:20px;color:rgb(10,20,30);line-height:30px}#t{display:none}
</style></head><body><div id="p"><div id="t"></div></div></body></html>`;

/** Código para la página: `describir(elementos)` devuelve lo que necesita saber de ellos `tests/chromium/comun/arbol.rs`. */
export const ARBOL = `
const ESTADOS = ['hover','active','focus','focus-visible','focus-within','target','link','visited','checked','indeterminate','disabled',
  'enabled','read-only','read-write','placeholder-shown','default','required','optional','valid','invalid','in-range','out-of-range',
  'user-valid','user-invalid','autofill','fullscreen','modal','popover-open','open','defined','playing','paused','muted'];
const describir = (lista) => lista.map((e) => ({ padre: lista.indexOf(e.parentElement), nombre: e.localName, espacio: e.namespaceURI,
  atributos: [...e.attributes].map((a) => [a.namespaceURI, a.localName, a.value]),
  vacio: ![...e.childNodes].some((n) => n.nodeType === 1 || (n.nodeType === 3 && n.data)),
  estados: ESTADOS.filter((s) => { try { return e.matches(':' + s); } catch { return false; } }),
  derecha: e.matches(':dir(rtl)') }));
`;

let despierto = false;

/** Evalúa una expresión de JavaScript en una página con ese HTML. */
export async function evaluar(html, expresion, op = {}) {
  // El oráculo se cierra solo cuando nadie le habla. Una consulta por la vía normal lo arranca; las demás van directas, que es mucho
  // más rápido que lanzar un Node por cada una.
  if (!despierto) execFileSync(process.execPath, [join(RAIZ, 'herramientas/oraculo.mjs'), 'evaluar', '-', '1'], { input: '' });
  despierto = true;
  const { puerto } = JSON.parse(readFileSync(ESTADO, 'utf8'));
  const url = 'data:text/html;charset=utf-8,' + encodeURIComponent(html);
  const r = await (await fetch(`http://127.0.0.1:${puerto}/`, { method: 'POST', body: JSON.stringify({ url, expresion, ...op }) })).json();
  if (r.error) throw new Error(r.error);
  return r.valor;
}

export function leerCasos(filtro = () => true, archivos = /^\d+-.*\.txt$/) {
  const dir = join(PRUEBAS, 'casos'), casos = [], vistos = new Set();
  for (const f of readdirSync(dir).filter((f) => archivos.test(f)).sort()) {
    let props = [];
    for (const linea of readFileSync(join(dir, f), 'utf8').split('\n')) {
      if (!linea.trim() || linea.startsWith('##')) continue;
      const m = /^\[([-a-z\s]+)\]$/.exec(linea);
      if (m) { props = m[1].trim().split(/\s+/); continue; }
      for (const p of props) {
        const clave = p + '\t' + linea;
        if (filtro(p) && !vistos.has(clave)) { vistos.add(clave); casos.push([p, linea]); }
      }
    }
  }
  return casos;
}

/** Escribe filas separadas por tabuladores en `tests/datos`. Los campos llevan escapados tabuladores, saltos de línea y barras invertidas. */
export function guardar(archivo, filas) {
  const limpio = (x) => x.replaceAll('\\', '\\\\').replaceAll('\t', '\\t').replaceAll('\n', '\\n');
  writeFileSync(join(PRUEBAS, 'datos', archivo), filas.map((f) => f.map(limpio).join('\t')).join('\n') + '\n');
}

const DECLARACIONES = (casos) => `(() => {
  const t = document.getElementById('t'), cs = getComputedStyle(t), s = t.style;
  return ${JSON.stringify(casos)}.map(([p, v]) => {
    s.cssText = ''; s.setProperty(p, v);
    const css = s.cssText, largas = [];
    if (!css) return [p, v, '', ''];
    for (let i = 0; i < s.length; i++) largas.push(s[i]);
    const fila = [p, v, css, cs.getPropertyValue(p)];
    if (!(largas.length === 1 && largas[0] === p)) fila.push(largas.map((l) => l + ': ' + s.getPropertyValue(l)).join(' ¦ '));
    return fila;
  });
})()`;

async function declaraciones(casos) {
  const filas = [];
  for (let i = 0; i < casos.length; i += 1500) filas.push(...(await evaluar(PAGINA, DECLARACIONES(casos.slice(i, i + 1500)))));
  return filas;
}

const BLOQUES = (casos) => `(() => {
  const t = document.getElementById('t'), cs = getComputedStyle(t), s = t.style;
  return ${JSON.stringify(casos)}.map((caso) => {
    s.cssText = '';
    const pasos = caso.split(' ¦ ').map((paso) => /^(quitar |! )?([^:]+)(?:: ([^]*))?$/.exec(paso));
    for (const [, orden, p, v] of pasos) if (orden === 'quitar ') s.removeProperty(p); else s.setProperty(p, v, orden ? 'important' : '');
    const leer = (estilo) => [...new Set(pasos.map((paso) => paso[2]))].map((p) => p + ': ' + estilo.getPropertyValue(p)).join(' ¦ ');
    return [caso, s.cssText, leer(s), leer(cs)];
  });
})()`;

const CAJAS = (casos) => `(() => {
  const t = document.getElementById('t'), cs = getComputedStyle(t), s = t.style;
  return ${JSON.stringify(casos)}.flatMap(([p, v]) => {
    s.cssText = 'display:block;box-sizing:border-box;width:120px;height:80px;border:3px solid;padding:7px'; s.setProperty(p, v);
    return s.getPropertyValue(p) ? [[p, v, cs.getPropertyValue(p)]] : [];
  });
})()`;

/** Pone cada valor con `poner(elemento, propiedad, valor)` y mira si cambia lo calculado. */
const ATRIBUTOS = (casos, poner) => `(() => {
  const t = document.getElementById('t'), cs = getComputedStyle(t), poner = ${poner};
  return ${JSON.stringify(casos)}.map(([p, v]) => {
    const antes = cs.getPropertyValue(p), quitar = poner(t, p, v), despues = cs.getPropertyValue(p);
    quitar();
    return [p, v, despues === antes ? '' : despues];
  });
})()`;

/** Para cada pseudoelemento y propiedad larga, el primer valor de los casos que cambia algo o, si ninguno lo hace, uno que en otro sitio sí. */
const PSEUDOELEMENTOS = (casos, pseudos) => `(() => {
  const t = document.getElementById('t'), hoja = document.createElement('style'), prueba = document.createElement('div').style, valores = new Map();
  document.head.append(hoja);
  const calculado = (pseudo, p, v) => { hoja.textContent = v ? '#t' + pseudo + '{' + p + ':' + v + '}' : ''; return getComputedStyle(t, pseudo).getPropertyValue(p); };
  for (const [p, v] of ${JSON.stringify(casos)}) {
    if (CSS.supports('width', v) && /^[a-z-]+$/.test(v) && CSS.supports('color', v)) continue;
    prueba.cssText = ''; prueba.setProperty(p, v);
    const probados = valores.get(p) ?? [];
    if (prueba.length !== 1 || prueba[0] !== p || probados.length > 3 || calculado('::before', p, v) === calculado('::before', p)) continue;
    valores.set(p, [...probados, v]);
  }
  return ${JSON.stringify(pseudos)}.flatMap((pseudo) => [...valores].map(([p, probados]) => {
    const antes = calculado(pseudo, p), eficaz = probados.find((v) => calculado(pseudo, p, v) !== antes);
    return [pseudo, p, eficaz ?? probados[0], eficaz ? calculado(pseudo, p, eficaz) : ''];
  }));
})()`;

const [orden, ...resto] = import.meta.main ? process.argv.slice(2) : [];
if (orden === 'declaraciones') {
  const filas = await declaraciones(leerCasos());
  guardar('declaraciones.tsv', filas);
  console.log(`${filas.length} declaraciones, ${filas.filter((f) => !f[2]).length} inválidas`);
} else if (orden === 'bloques') {
  const casos = [...new Set(readFileSync(join(PRUEBAS, 'casos/bloques.txt'), 'utf8').split('\n').filter((l) => l && !l.startsWith('##')))];
  const filas = await evaluar(PAGINA, BLOQUES(casos));
  guardar('bloques.tsv', filas);
  console.log(`${filas.length} bloques modificados`);
} else if (orden === 'cajas') {
  const filas = await evaluar(PAGINA, CAJAS(leerCasos((p) => /^(transform|transform-origin|perspective-origin)$/.test(p))));
  guardar('cajas.tsv', filas);
  console.log(`${filas.length} valores con caja`);
} else if (orden === 'quirks') {
  const estilo = `(t, p, v) => { t.setAttribute('style', p + ':' + v); return () => t.removeAttribute('style'); }`;
  const filas = await evaluar(PAGINA.replace('<!DOCTYPE html>', ''), ATRIBUTOS(leerCasos(undefined, /^quirks\.txt$/), estilo));
  guardar('quirks.tsv', filas);
  console.log(`${filas.length} declaraciones en modo de compatibilidad, ${filas.filter((f) => f[2]).length} con efecto`);
} else if (orden === 'atributos-svg') {
  const atributo = `(t, p, v) => { t.setAttribute(p, v); return () => t.removeAttribute(p); }`;
  const pagina = PAGINA.replace('<div id="t"></div>', '<svg style="display:none"><rect id="t"/></svg>').replace('#t{display:none}', '');
  const filas = await evaluar(pagina, ATRIBUTOS(leerCasos(undefined, /^atributos-svg\.txt$/), atributo));
  guardar('atributos-svg.tsv', filas);
  console.log(`${filas.length} atributos de SVG, ${filas.filter((f) => f[2]).length} con efecto`);
} else if (orden === 'pseudoelementos') {
  const pseudos = ['::first-line', '::first-letter', '::marker', '::selection'];
  const filas = await evaluar(PAGINA, PSEUDOELEMENTOS(leerCasos(), pseudos));
  guardar('pseudoelementos.tsv', filas);
  console.log(`${filas.length} propiedades de pseudoelementos, ${filas.filter((f) => f[3]).length} aceptadas`);
} else if (orden === 'colores-viejos') {
  // El texto se guarda como estaba, en JSON, y el color va vacío si el atributo no hace nada.
  const casos = readFileSync(join(PRUEBAS, 'casos/colores-viejos.txt'), 'utf8').split('\n').filter((l) => l && !l.startsWith('##'));
  const filas = await evaluar('<!DOCTYPE html><font id="t"></font>', `[${casos}].map((texto) => {
    const t = document.getElementById('t'); t.setAttribute('color', texto);
    const color = getComputedStyle(t).color;
    document.body.style.color = 'rgb(7, 77, 177)'; const heredado = getComputedStyle(t).color === 'rgb(7, 77, 177)'; document.body.style.color = '';
    return [JSON.stringify(texto), heredado ? '' : color]; })`);
  guardar('colores-viejos.tsv', filas);
  console.log(`${filas.length} colores de atributos viejos`);
} else if (orden === 'ver') {
  const re = new RegExp(resto[0]);
  for (const [p, v, css, comp, largas] of await declaraciones(leerCasos((p) => re.test(p)))) {
    if (!css) { console.log(`${p}: ${v}\n    ✗`); continue; }
    console.log(`${p}: ${v}\n    ${css}\n  = ${comp}${largas ? '\n    ' + largas : ''}`);
  }
}
