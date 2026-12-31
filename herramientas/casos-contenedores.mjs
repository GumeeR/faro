#!/usr/bin/env node
// Banco de casos de flex, grid, tablas, columnas, tamaños intrínsecos y contenedores anidados.
//
//   node herramientas/casos-contenedores.mjs                     escribe todas las páginas y pide al oráculo lo esperado
//   node herramientas/casos-contenedores.mjs escribir            solo las páginas
//   node herramientas/casos-contenedores.mjs comprobar [patrón]  ¿puede fallar cada caso?, ¿sobra algo?, ¿se regenera idéntico?
//   node herramientas/casos-contenedores.mjs ver patrón          enseña el código de los casos y su geometría, para revisarlos
//   node herramientas/casos-contenedores.mjs podar               borra de los temas propios las páginas que ya no están en la lista
//
// Los casos están en `herramientas/casos-contenedores/*.mjs`: los escritos a mano, uno a uno, y las combinaciones, con bucles.
// Dentro de su texto, lo que da nombre al caso va marcado; la marca no llega a la página:
//
//   {{flex-shrink: 0}}        si se quita, la respuesta tiene que cambiar
//   {{row||column}}           si se cambia por lo que sigue a `||`, la respuesta tiene que cambiar
//   {{=column-rule: 9px}}     si se quita, la respuesta NO debe cambiar: eso es lo que prueba el caso
//
// `comprobar` lo verifica marca a marca contra el oráculo. Además quita, una a una, todas las declaraciones y atributos de la página:
// la que no cambia nada sobra, porque esconde lo que de verdad se prueba.
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, unlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const AQUI = dirname(fileURLToPath(import.meta.url)), RAIZ = dirname(AQUI);
const PAGINAS = join(RAIZ, 'crates/layout/tests/paginas');
const TEMAS = ['flex', 'grid', 'tablas', 'columnas', 'intrinseco', 'anidados'];
const FUENTE = 'recursos/fuentes/faro-cuadros.ttf';
const LIMITE_BYTES = 1536;

// ------------------------------------------------------------------ lista de casos

// Imágenes de un solo color con medidas propias. Van escritas para que no dependan de la versión de zlib.
const PNG = {
  '60x40': 'iVBORw0KGgoAAAANSUhEUgAAADwAAAAoAQAAAACKwKRSAAAADUlEQVR42mNgGAX0AAABaAABSuz1ewAAAABJRU5ErkJggg==',
  '40x60': 'iVBORw0KGgoAAAANSUhEUgAAACgAAAA8AQAAAAA8wsVNAAAADUlEQVR42mNgGAX0AAABaAABSuz1ewAAAABJRU5ErkJggg==',
  '120x80': 'iVBORw0KGgoAAAANSUhEUgAAAHgAAABQAQAAAAD64IwkAAAAEklEQVR42mNgGAWjYBSMgpEJAAUAAAEFu6vEAAAAAElFTkSuQmCC',
  '200x100': 'iVBORw0KGgoAAAANSUhEUgAAAMgAAABkAQAAAADr/UKmAAAAGUlEQVR42u3BgQAAAADDoPlTH+AKVQEAwBsKKAAB54Y7KQAAAABJRU5ErkJggg==',
  '30x30': 'iVBORw0KGgoAAAANSUhEUgAAAB4AAAAeAQAAAAATS5MPAAAADElEQVR42mNgGIwAAACWAAGNyMEhAAAAAElFTkSuQmCC',
  '16x16': 'iVBORw0KGgoAAAANSUhEUgAAABAAAAAQAQAAAAA3iMLMAAAADElEQVR42mNgIA0AAAAwAAEodEl9AAAAAElFTkSuQmCC',
  '300x200': 'iVBORw0KGgoAAAANSUhEUgAAASwAAADIAQAAAAB6pOH4AAAAHklEQVR42u3BMQEAAADCoPVPbQdvoAAAAAAAAADgNx54AAG94zQeAAAAAElFTkSuQmCC',
};
const casos = new Map();

async function cargar() {
  const dir = join(AQUI, 'casos-contenedores');
  for (const f of readdirSync(dir).filter((f) => f.endsWith('.mjs')).sort()) {
    const modulo = await import(pathToFileURL(join(dir, f)));
    modulo.default?.({ tema: (tema) => (nombre, comentario, css, html, op = {}) => anotar(tema, nombre, comentario, css, html, op), png });
  }
}
function anotar(tema, nombre, comentario, css, html, op) {
  const clave = `${tema}/${nombre}`;
  if (!TEMAS.includes(tema)) throw new Error(`tema desconocido: ${clave}`);
  if (!/^[a-z0-9]+(-[a-z0-9]+)*$/.test(nombre)) throw new Error(`nombre con caracteres raros: ${clave}`);
  if (casos.has(clave)) throw new Error(`nombre repetido: ${clave}`);
  if (/-->/.test(comentario) || !comentario) throw new Error(`comentario ausente o que cierra el comentario: ${clave}`);
  casos.set(clave, { clave, comentario, css, html, op });
}
export function png(medidas) {
  if (!PNG[medidas]) throw new Error(`no hay imagen de ${medidas}`);
  return `data:image/png;base64,${PNG[medidas]}`;
}

// ------------------------------------------------------------------ de caso a página

const MARCA = /\{\{(=?)((?:(?!\}\}|\|\|)[\s\S])*)(?:\|\|((?:(?!\}\})[\s\S])*))?\}\}/g;

// `quitar` es el número de la marca que se sustituye; -1, ninguna.
function pagina(c, quitar = -1, fuente = '../../../../../' + FUENTE) {
  let n = 0;
  const resolver = (t) => t.replace(MARCA, (_, _igual, texto, otra = '') => (n++ === quitar ? otra : texto));
  const css = resolver(c.css).split('\n').map((l) => l.trimEnd()).filter((l) => l.trim()).join('\n');
  const html = resolver(c.html).replace(/^\n+|\s+$/g, '');
  // El tipo de documento también puede ser lo que se prueba: `quirks: true` lo omite.
  return (c.op.quirks ? '' : '<!DOCTYPE html>\n') + (c.op.ventana ? `<!-- ventana ${c.op.ventana} -->\n` : '') + `<!-- ${c.comentario} -->\n`
    + `<meta charset="utf-8">\n<style>\n@font-face { font-family: Cuadros; src: url(${fuente}); font-weight: 1 1000 }\n`
    + `body { margin: 0; font: 20px/1 Cuadros; font-synthesis: none }\n${css}\n</style>\n${html}\n`;
}
const marcas = (c) => [...(c.css + '\n' + c.html).matchAll(MARCA)].map((m) => ({ igual: m[1] === '=', texto: m[2], otra: m[3] ?? '' }));

function escribir() {
  let nuevas = 0;
  for (const c of casos.values()) {
    const f = join(PAGINAS, c.clave + '.html'), texto = pagina(c);
    mkdirSync(dirname(f), { recursive: true });
    if (existsSync(f) && readFileSync(f, 'utf8') === texto) continue;
    writeFileSync(f, texto); nuevas++;
  }
  console.log(`${casos.size} páginas, ${nuevas} nuevas o cambiadas`);
  const sobran = sobrantes();
  if (sobran.length) console.log(`${sobran.length} páginas no están en la lista (podar las borra):\n  ${sobran.join('\n  ')}`);
}
// Solo mira los temas propios: en la misma carpeta escriben otros.
const sobrantes = () => TEMAS.filter((t) => existsSync(join(PAGINAS, t))).flatMap((t) => readdirSync(join(PAGINAS, t)).filter((f) => f.endsWith('.html') || f.endsWith('.json'))
  .map((f) => `${t}/${f}`)).filter((f) => !casos.has(f.replace(/\.\w+$/, '')));

function dorar() {
  for (const t of TEMAS) if (existsSync(join(PAGINAS, t))) {
    process.stdout.write(`${t}: `);
    const r = spawnSync(process.execPath, [join(AQUI, 'oraculo.mjs'), 'dorar', 'geometria', join(PAGINAS, t)], { stdio: 'inherit' });
    if (r.status) process.exitCode = 1;
  }
}

// ------------------------------------------------------------------ consultas al oráculo

const ESTADO = process.env.ORACULO_ESTADO ?? join(tmpdir(), 'faro-oraculo.json');
async function pedir(cuerpo) {
  if (!existsSync(ESTADO)) throw new Error('el oráculo no está en marcha: node herramientas/oraculo.mjs servir');
  const r = await (await fetch(`http://127.0.0.1:${JSON.parse(readFileSync(ESTADO, 'utf8')).puerto}/`, { method: 'POST', body: JSON.stringify(cuerpo) })).json();
  if (r.error) throw new Error(r.error);
  return r.valor;
}
// La misma medición que usa `dorar`: se lee de su código para que no pueda haber dos versiones.
const GEOMETRIA = /const GEOMETRIA = `([\s\S]*?)`;/.exec(readFileSync(join(AQUI, 'oraculo.mjs'), 'utf8'))?.[1];
if (!GEOMETRIA) throw new Error('no encuentro GEOMETRIA en oraculo.mjs');

// Las variantes van a archivos temporales: una página `data:` no tiene permiso para leer la fuente del disco.
const FUENTE_ABSOLUTA = `"${pathToFileURL(join(RAIZ, FUENTE)).href}"`;
let temporal;
async function consulta(c, quitar, expresion) {
  temporal ??= mkdtempSync(join(tmpdir(), 'casos-contenedores-'));
  const [, ancho, alto, escala] = /^(\d+)x(\d+)(?:@([\d.]+))?$/.exec(c.op.ventana ?? '800x600');
  const f = join(temporal, `${c.clave.replace('/', '-')}.${quitar + 1}.html`);
  writeFileSync(f, pagina(c, quitar, FUENTE_ABSOLUTA));
  return pedir({ url: pathToFileURL(f).href, ancho: +ancho, alto: +alto, escala: +(escala ?? 1), expresion });
}
// Pocas a la vez: el oráculo es de todo el equipo.
async function aLaVez(lista, f, n = 6) {
  const cola = lista.entries(), salida = new Array(lista.length);
  await Promise.all(Array.from({ length: n }, async () => { for (const [i, x] of cola) salida[i] = await f(x); }));
  return salida;
}

// ------------------------------------------------------------------ comprobar

// Corre dentro de la página. Quita cada declaración y cada atributo y anota los que no cambian nada.
const INERTES = `(async () => {
  const geo = () => JSON.stringify(${GEOMETRIA}), base = geo(), fuera = [], avisos = [];
  // Trozos [inicio, fin, texto] de cada declaración, sin confundirse con comillas, paréntesis ni llaves anidadas.
  const trozos = (t) => { const r = []; let a = 0, par = 0, com = '';
    for (let i = 0; i <= t.length; i++) { const k = t[i];
      if (com) { if (k === com) com = ''; continue; }
      if (k === '"' || k === "'") com = k; else if (k === '(') par++; else if (k === ')') par--;
      else if (!par && (k === '{')) a = i + 1;
      else if (!par && (k === ';' || k === '}' || k === undefined)) { const d = t.slice(a, i); if (d.trim() && d.includes(':')) r.push([a, k === ';' ? i + 1 : i, d.trim()]); a = i + 1; } }
    return r; };
  // La regla de la fuente y la de body se quedan donde están: tocarlas haría recargar la fuente.
  const hoja = document.querySelector('style'), css = hoja.textContent.split('\\n').slice(3).join('\\n');
  while (hoja.sheet.cssRules.length > 2) hoja.sheet.deleteRule(2);
  const otra = document.head.appendChild(document.createElement('style')); otra.textContent = css;
  if (geo() !== base) avisos.push('separar la hoja cambia la geometría');
  for (const [a, b, d] of trozos(css)) { otra.textContent = css.slice(0, a) + css.slice(b); if (geo() === base) fuera.push(d.replace(/\\s+/g, ' ')); }
  otra.textContent = css;
  const LIBRES = ['class', 'id', 'src', 'alt', 'href', 'name', 'type', 'value', 'placeholder', 'for', 'viewBox', 'xmlns', 'd', 'fill'];
  for (const e of document.body.querySelectorAll('*')) for (const { name, value } of [...e.attributes]) {
    if (name === 'style') { for (const [a, b, d] of trozos(value)) { e.setAttribute('style', value.slice(0, a) + value.slice(b)); if (geo() === base) fuera.push('style: ' + d); } e.setAttribute('style', value); }
    else if (!LIBRES.includes(name)) { e.removeAttribute(name); if (geo() === base) fuera.push(name + '="' + value + '"'); e.setAttribute(name, value); } }
  if (geo() !== base) avisos.push('no se pudo dejar la página como estaba');
  // Fuera de la fuente de pruebas, la geometría depende del equipo.
  const ENCUADRE = /^(BUTTON|INPUT|SELECT|TEXTAREA)$/;
  for (const e of document.querySelectorAll('body, body *')) { const s = getComputedStyle(e);
    if (([...e.childNodes].some((n) => n.nodeType === 3 && n.data.trim()) || ENCUADRE.test(e.tagName)) && !/^Cuadros/.test(s.fontFamily) && s.display !== 'none' && e.localName !== 'option') avisos.push('otra fuente en <' + e.localName + '>'); }
  if (![...document.fonts].every((f) => f.status === 'loaded') && document.body.textContent.trim()) avisos.push('la fuente no se ha cargado');
  return { base, fuera, avisos };
})()`;

// Los caracteres que dibuja la fuente (los tramos de `characters()` en fuente-cuadros.py).
const EN_FUENTE = [[0x20, 0x7e], [0xa0, 0x17f], [0x300, 0x36f], [0x391, 0x3c9], [0x400, 0x45f], [0x5d0, 0x5ea], [0x621, 0x64a], [0x2010, 0x2010], [0x2013, 0x2022],
  [0x2026, 0x2026], [0x3000, 0x3011], [0x3041, 0x3096], [0x30a1, 0x30fc], [0x4e00, 0x4eff], [0xac00, 0xac7f], [0xff01, 0xff5e]];
// Caracteres sin dibujo propio, que solo dirigen la composición: tabulador, salto, guion discrecional, ancho cero, bidi.
const SIN_DIBUJO = [0x9, 0xa, 0xad, 0x200b, 0x200c, 0x200d, 0x200e, 0x200f, 0x2028, 0x2060];

function lint(c, texto) {
  const mal = [], sinDatos = texto.replace(/data:[^"')]+/g, 'data:'), cuerpo = sinDatos.slice(sinDatos.indexOf('</style>') + 8);
  if (/<script|javascript:|\son[a-z]+=/i.test(texto)) mal.push('lleva guiones');
  if (/https?:\/\//.test(sinDatos)) mal.push('pide algo a la red');
  if (Buffer.byteLength(sinDatos) > LIMITE_BYTES && !c.op.grande) mal.push(`ocupa ${Buffer.byteLength(sinDatos)} bytes`);
  for (const k of cuerpo.replace(/<!--[\s\S]*?-->|<[^>]*>/g, '')) { const p = k.codePointAt(0); if (!SIN_DIBUJO.includes(p) && !EN_FUENTE.some(([a, b]) => p >= a && p <= b)) mal.push(`U+${p.toString(16)} no está en la fuente`); }
  // Un caso de un tema no se apoya en los otros, salvo que lo anuncie (`usa: 'grid'`); en `anidados` e `intrinseco` se mezclan a propósito.
  const tema = c.clave.split('/')[0], usa = c.op.usa ?? '';
  if (tema !== 'anidados' && tema !== 'intrinseco') for (const [otro, re] of [['flex', /display: (inline-)?flex/], ['grid', /display: (inline-)?grid/], ['tablas', /<table|display: (inline-)?table/], ['columnas', /column-(count|width)|columns:/], ['absolutos', /position: (absolute|fixed)/]])
    if (otro !== tema && re.test(sinDatos) && !usa.includes(otro)) mal.push(`usa ${otro} sin decirlo`);
  return mal;
}

const difiere = (a, b) => a !== b;
async function comprobar(patron) {
  const re = new RegExp(patron ?? '.'), lista = [...casos.values()].filter((c) => re.test(c.clave));
  let marcasVistas = 0, iguales = 0, fallos = 0;
  const mal = (c, que) => { fallos++; console.log(`${c.clave}: ${que}`); }, huellas = new Map();
  await aLaVez(lista, async (c) => { try {
    const texto = pagina(c), f = join(PAGINAS, c.clave), ms = marcas(c);
    for (const m of lint(c, texto)) mal(c, m);
    if (/\{\{|\}\}/.test(texto)) mal(c, 'queda una marca sin cerrar');
    if (!ms.length) mal(c, 'no marca nada: no se sabe si puede fallar');
    const { base, fuera, avisos } = await consulta(c, -1, INERTES);
    for (const a of avisos) mal(c, a);
    for (const d of fuera) if (!ms.some((m) => m.igual && m.texto.replace(/\s+/g, ' ').includes(d.replace(/^style: /, '')))) mal(c, `sobra «${d}»: quitarlo no cambia nada`);
    for (const [i, m] of ms.entries()) {
      const cambia = difiere(base, JSON.stringify(await consulta(c, i, GEOMETRIA)));
      marcasVistas++; if (m.igual) iguales++;
      if (cambia === m.igual) mal(c, m.igual ? `«${m.texto}» no debía cambiar nada y cambia` : `no prueba «${m.texto}»${m.otra ? ` frente a «${m.otra}»` : ''}: la respuesta es la misma`);
    }
    if (!existsSync(f + '.html') || readFileSync(f + '.html', 'utf8') !== texto) mal(c, 'la página del repositorio no es la que se genera');
    else if (!existsSync(f + '.json') || readFileSync(f + '.json', 'utf8') !== base + '\n') mal(c, 'el .json del repositorio no es lo que contesta el oráculo');
    const gemelo = huellas.get(base); gemelo ? mal(c, `misma geometría que ${gemelo}`) : huellas.set(base, c.clave);
  } catch (e) { mal(c, e.message); } });
  console.log(`${lista.length} casos y ${marcasVistas} marcas (${iguales} de no cambiar): ${fallos ? fallos + ' avisos' : 'todo en orden'}`);
  if (fallos) process.exitCode = 1;
}

// ------------------------------------------------------------------ ver

const cortar = (v) => String(Math.round(v * 100) / 100);
function resumen(g) {
  const L = [], nivel = (r) => r.split('>').length - 2;
  for (const c of g.cajas) {
    const de = c.rects ? ` rects[${c.rects.map((r) => r.map(cortar).join(',')).join(' | ')}]` : '';
    L.push('  '.repeat(nivel(c.ruta)) + c.ruta.split('>').at(-1) + (c.id ? '#' + c.id : '') + ` ${cortar(c.x)},${cortar(c.y)} ${cortar(c.w)}x${cortar(c.h)}${de}${c.scr ? ` scr ${c.scr.join('x')}` : ''}`);
    for (const t of g.textos.filter((t) => t.ruta === c.ruta)) L.push('  '.repeat(nivel(c.ruta) + 1) + `"${t.n}" ` + t.rects.map((r) => r.map(cortar).join(',')).join(' | '));
  }
  return L.join('\n');
}
async function ver(patron, breve) {
  for (const c of [...casos.values()].filter((c) => new RegExp(patron).test(c.clave))) {
    const g = await consulta(c, -1, GEOMETRIA);
    console.log(`\n### ${c.clave}\n${breve ? c.comentario : pagina(c).split('\n').slice(c.op.quirks ? 0 : 1).filter((l) => !/^(<meta|@font-face|body \{ margin: 0; font|<\/?style>)/.test(l)).join('\n').replace(/data:image\/png[^"')]+/g, 'PNG').trim()}\n${resumen(g)}`);
  }
}

const [orden = 'todo', ...resto] = process.argv.slice(2);
try {
  await cargar();
  if (orden === 'todo') { escribir(); dorar(); }
  else if (orden === 'escribir') escribir();
  else if (orden === 'comprobar') await comprobar(resto[0]);
  else if (orden === 'ver' && resto[0]) await ver(resto[0], resto[1] === 'breve');
  else if (orden === 'podar') for (const f of sobrantes()) { unlinkSync(join(PAGINAS, f)); console.log('borrado', f); }
  else { console.error(readFileSync(fileURLToPath(import.meta.url), 'utf8').split('\n').slice(1, 10).map((l) => l.replace(/^\/\/ ?/, '')).join('\n')); process.exitCode = 2; }
} catch (e) { console.error('casos-contenedores:', e.message); process.exitCode = 1; }
if (temporal) rmSync(temporal, { recursive: true, force: true });
