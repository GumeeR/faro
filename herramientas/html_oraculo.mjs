// Consultas al oráculo (herramientas/oraculo.mjs) para los guiones de `dom` y `html`: evaluar en un Chromium una expresión tan larga como
// haga falta, y los volcados de árboles que comparten el generador de pruebas y las páginas aleatorias.
import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const ESTADO = process.env.ORACULO_ESTADO ?? join(tmpdir(), 'faro-oraculo.json');
const PAGINA = 'data:text/html;charset=utf-8,<!DOCTYPE html><title>oráculo</title>';

/** Hace una petición al servidor. Falla si no hay ninguno: se cierra solo a los dos minutos sin trabajo. */
const llamar = async (pedido) => {
  const { puerto } = JSON.parse(readFileSync(ESTADO, 'utf8'));
  // Solo ASCII: el servidor junta los trozos de la petición como texto, y uno que parta un carácter lo estropea.
  const body = JSON.stringify(pedido).replace(/[\x7f-\uffff]/g, (c) => '\\u' + c.charCodeAt(0).toString(16).padStart(4, '0'));
  const respuesta = await fetch(`http://127.0.0.1:${puerto}/`, { method: 'POST', body });
  return respuesta.json();
};

/** Evalúa una expresión de JavaScript en una página vacía de Chromium y devuelve su valor. */
export async function evaluar(expresion, url = PAGINA) {
  const pedido = { url, expresion };
  const r = await llamar(pedido).catch(() => {
    // Cualquier orden de oraculo.mjs lo arranca y espera a que esté listo.
    const orden = fileURLToPath(new URL('oraculo.mjs', import.meta.url));
    const { status, stderr } = spawnSync(process.execPath, [orden, 'evaluar', PAGINA, '1']);
    if (status !== 0) throw new Error('el oráculo no arranca: ' + stderr);
    return llamar(pedido);
  });
  if (r.error) throw new Error(r.error);
  return r.valor;
}

/**
 * Si un HTML dejaría a Chromium 159 en un bucle infinito: un `<option selected>` dentro de otra opción, con un `<selectedcontent>` cerca.
 *
 * El oráculo no puede interrumpirlo, así que cada caso de estos le deja una página inservible hasta que se reinicia, y solo tiene cuatro para
 * todos. Por eso se comprueba aquí, antes de mandar nada, y se peca de precavido.
 */
export function cuelgaChromium(html) {
  if (!/selectedcontent/i.test(html)) return false;
  let dentro = false, suelto = false, bloque = false;
  for (const [, fin, nombre] of html.matchAll(/<(\/?)([a-z][^\s/>]*)/gi)) {
    const n = nombre.toLowerCase();
    if (n === 'option') {
      if (!fin && dentro && (suelto || bloque)) return true;
      // `</option>` no puede atravesar un elemento de los que cierran el paso.
      if (!fin || !bloque) { dentro = !fin; suelto = false; }
    } else if (dentro && !fin && n !== 'optgroup') {
      if (/^(a|b|i|u|s|em|strong|span|small|font|code|br|img|hr|input|wbr)$/.test(n)) suelto = true;
      else bloque = true;
    }
  }
  return false;
}

/** Aplica una función (que se envía como texto) a cada elemento de una lista, por lotes. */
export async function evaluarLista(funcion, lista, porLote = 400) {
  const peligroso = lista.find((x) => cuelgaChromium(typeof x === 'string' ? x : JSON.stringify(x)));
  if (peligroso) throw new Error('este caso colgaría al oráculo: ' + JSON.stringify(peligroso));
  const salida = [];
  for (let i = 0; i < lista.length; i += porLote) {
    const lote = JSON.stringify(lista.slice(i, i + porLote));
    salida.push(...await evaluar(`(() => { ${VOLCADO}; const f = ${funcion}; return ${lote}.map((x) => f(x)); })()`));
  }
  return salida;
}

// Corre dentro de la página. El formato es el de Document::outline, en crates/dom/src/outline.rs.
export const VOLCADO = `
const NS = { 'http://www.w3.org/2000/svg': 'svg ', 'http://www.w3.org/1998/Math/MathML': 'math ' };
const AN = { 'http://www.w3.org/1999/xlink': 'xlink ', 'http://www.w3.org/XML/1998/namespace': 'xml ', 'http://www.w3.org/2000/xmlns/': 'xmlns ' };
const URLS = { svg: 'http://www.w3.org/2000/svg', math: 'http://www.w3.org/1998/Math/MathML' };
const volcar = (nodos) => {
  const L = [];
  const ver = (n, k) => { const p = '| ' + '  '.repeat(k);
    if (n.nodeType === 10) L.push(p + '<!DOCTYPE ' + n.name + (n.publicId || n.systemId ? ' "' + n.publicId + '" "' + n.systemId + '"' : '') + '>');
    else if (n.nodeType === 8) L.push(p + '<!-- ' + n.data + ' -->');
    else if (n.nodeType === 7) L.push(p + '<?' + n.target + ' ' + n.data + '?>');
    else if (n.nodeType === 3 || n.nodeType === 4) L.push(p + '"' + n.data + '"');
    else if (n.nodeType === 1) {
      L.push(p + '<' + (NS[n.namespaceURI] ?? '') + n.localName + '>');
      const a = [...n.attributes].map((t) => [(AN[t.namespaceURI] ?? '') + (t.namespaceURI ? t.localName : t.name), t.value]);
      a.sort((x, y) => (x[0] < y[0] ? -1 : x[0] > y[0] ? 1 : 0));
      for (const [c, v] of a) L.push(p + '  ' + c + '="' + v + '"');
      if (n.shadowRoot) { L.push(p + '  #shadow-root'); for (const h of n.shadowRoot.childNodes) ver(h, k + 2); }
      if (n.localName === 'template' && n.content) { L.push(p + '  content'); for (const h of n.content.childNodes) ver(h, k + 2); }
      for (const h of n.childNodes) ver(h, k + 1); } };
  for (const n of nodos) ver(n, 0);
  return L.map((l) => l + '\\n').join('');
};`;

// Un documento normal se analiza con los guiones activados y los de DOMParser sin ellos: cambia <noscript> y <template shadowrootmode>.
// `new Range().createContextualFragment` ejecutaría guiones; `innerHTML` no.
const ARBOL = `(caso) => {
  const xml = (n) => new XMLSerializer().serializeToString(n);
  const todo = (d) => [volcar(d.childNodes), d.documentElement.outerHTML, xml(d)];
  if (caso.context) {
    const [espacio, nombre] = caso.context.includes(' ') ? caso.context.split(' ') : ['', caso.context];
    const donde = caso.scripting ? document : document.implementation.createHTMLDocument('');
    const e = espacio ? donde.createElementNS(URLS[espacio], nombre) : donde.createElement(nombre);
    e.innerHTML = caso.data;
    return [volcar((e.content ?? e).childNodes), e.innerHTML, xml(e)];
  }
  if (!caso.scripting) return todo(new DOMParser().parseFromString(caso.data, 'text/html'));
  const marco = document.createElement('iframe');
  document.body.append(marco);
  const d = marco.contentDocument;
  d.open(); d.write(caso.data); d.close();
  const t = todo(d);
  marco.remove();
  return t;
}`;

/** Lo que hace Chromium con casos `{ data, context?, scripting? }`: el árbol en el formato de `Document::outline`, su HTML y su XML. */
export const arbolesDeChromium = (casos) => evaluarLista(ARBOL, casos);
