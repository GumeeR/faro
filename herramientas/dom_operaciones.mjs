#!/usr/bin/env node
// Escribe crates/dom/tests/datos/operaciones.json: programas aleatorios de operaciones del DOM con lo que hace Chromium en cada paso.
//
//   node herramientas/dom_operaciones.mjs [programas] [pasos]
//
// Cada programa parte de los mismos nodos, numerados. Un paso es una lista [operación, ...argumentos] en la que los nodos son números. De
// cada uno se guarda el resultado (o el error) y los registros que recibe un MutationObserver apuntado a todos los nodos. Lo que
// crean los pasos se numera a continuación. crates/dom/tests/operaciones.rs repite los programas y compara.
import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { evaluar } from './html_oraculo.mjs';

const [programas = 160, pasos = 45] = process.argv.slice(2).map(Number);

function azar(semilla) {
  let s = semilla >>> 0;
  const f = () => { s = (s + 0x6d2b79f5) >>> 0; let t = Math.imul(s ^ (s >>> 15), 1 | s); t ^= t + Math.imul(t ^ (t >>> 7), 61 | t); return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
  return { hasta: (n) => Math.floor(f() * n), uno: (l) => l[Math.floor(f() * l.length)], si: (p) => f() < p };
}

const TEXTOS = ['', 'uno', 'dos tres', 'a😀b', '\n ', 'ñ'];
const IDS = ['a', 'b', 'c', '', 'A'];
const NOMBRES = ['id', 'ID', 'class', 'title', 'a b', '', 'data-x', '1<', 'xlink:href'];

function programa(semilla) {
  const r = azar(semilla), lista = [];
  // Un documento con cuerpo, para que haya nodos conectados desde el principio.
  lista.push(['append', 0, 2], ['append', 0, 3], ['append', 3, 4], ['append', 4, 5], ['append', 4, 6], ['append', 5, 10]);
  // Cuántos nodos habrá de verdad depende de los pasos: se apunta alto y quien ejecuta aplica el módulo.
  const n = () => r.si(0.75) ? r.hasta(18) : r.hasta(60);
  for (let i = 0; i < pasos; i++) {
    lista.push(r.uno([
      () => ['append', n(), n()], () => ['append', n(), n()], () => ['append', n(), n()],
      () => ['insertBefore', n(), n(), r.si(0.3) ? null : n()],
      // Con referencias que sí son hijas del padre: elegidas al azar casi nunca lo serían.
      () => ['insertAt', n(), n(), r.hasta(4)], () => ['insertAt', n(), n(), r.hasta(4)], () => ['replaceAt', n(), n(), r.hasta(3)],
      () => ['replaceChild', n(), n(), n()], () => ['removeChild', n(), n()], () => ['removeAt', n(), r.hasta(3)], () => ['remove', n()],
      () => ['replaceChildren', n(), r.si(0.2) ? null : n()], () => ['setTextContent', n(), r.uno(TEXTOS)], () => ['normalize', n()],
      () => ['clone', n(), r.si(0.7)], () => ['adopt', r.hasta(2), n()], () => ['splitText', n(), r.hasta(5)],
      () => ['replaceData', n(), r.hasta(4), r.hasta(3), r.uno(TEXTOS)], () => ['substringData', n(), r.hasta(4), r.hasta(3)],
      () => ['setAttribute', n(), 'id', r.uno(IDS)], () => ['setAttribute', n(), r.uno(NOMBRES), r.uno(IDS)], () => ['removeAttribute', n(), r.uno(NOMBRES)],
      () => ['toggleAttribute', n(), r.uno(NOMBRES), r.uno([null, true, false])], () => ['setAttributeNS', n(), r.uno(['', 'http://www.w3.org/1999/xlink', 'urn:x']), r.uno(['xlink:href', 'href', 'y:z', 'id'])],
      () => ['attachShadow', n(), r.si(0.5)], () => ['byId', r.uno(IDS)], () => ['byId', r.uno(IDS)], () => ['compare', n(), n()], () => ['equal', n(), n()],
      () => ['info', n()],
    ])());
  }
  return lista;
}

// Corre dentro de la página: ejecuta un programa y devuelve lo que pasa en cada paso.
const EJECUTAR = `(programa) => {
  const d0 = document.implementation.createHTMLDocument(''), d1 = document.implementation.createHTMLDocument('');
  d0.replaceChildren(); d1.replaceChildren();
  const nodos = [], numero = new Map(), observador = new MutationObserver(() => {});
  const apuntar = (raiz) => { for (const n of [raiz, ...todos(raiz)]) if (!numero.has(n)) { numero.set(n, nodos.length); nodos.push(n);
    observador.observe(n, { childList: true, attributes: true, characterData: true, attributeOldValue: true, characterDataOldValue: true }); } };
  const todos = (raiz) => { const l = []; const ver = (n) => { if (n.content && n.localName === 'template') { l.push(n.content); ver(n.content); }
    if (n.shadowRoot) { l.push(n.shadowRoot); ver(n.shadowRoot); } for (const h of n.childNodes) { l.push(h); ver(h); } }; ver(raiz); return l; };
  const el = (t, id) => { const e = d0.createElement(t); if (id) e.id = id; return e; };
  const g = d0.createElementNS('http://www.w3.org/2000/svg', 'g'); g.setAttributeNS('http://www.w3.org/1999/xlink', 'xlink:href', '#a');
  for (const n of [d0, d1, d0.implementation.createDocumentType('html', '', ''), el('html'), el('body'), el('div', 'a'), el('p', 'b'), el('span', 'a'), el('template', 'c'),
    d0.createTextNode('uno'), d0.createTextNode('dos'), d0.createTextNode(''), d0.createComment('nota'), d0.createDocumentFragment(), g, el('div', 'b')]) apuntar(n);
  const ref = (n) => n == null ? '-' : numero.has(n) ? String(numero.get(n)) : '?';
  const N = (i) => i == null ? null : nodos[i % nodos.length];
  const hijo = (p, i) => p.childNodes ? p.childNodes[i % (p.childNodes.length || 1)] ?? null : null;
  const pasos = {
    append: (p, c) => { N(p).appendChild(N(c)); }, insertBefore: (p, c, b) => { N(p).insertBefore(N(c), N(b)); },
    insertAt: (p, c, i) => { N(p).insertBefore(N(c), hijo(N(p), i)); }, replaceAt: (p, c, i) => { const h = hijo(N(p), i); if (h) N(p).replaceChild(N(c), h); },
    replaceChild: (p, c, o) => { N(p).replaceChild(N(c), N(o)); }, removeChild: (p, c) => { N(p).removeChild(N(c)); },
    removeAt: (p, i) => { const h = hijo(N(p), i); if (h) N(p).removeChild(h); }, remove: (n) => { N(n).remove?.(); },
    // Con un fragmento no sirve de referencia: Chromium lo vacía antes de comprobar si puede insertarlo, al contrario que la norma.
    replaceChildren: (p, c) => { if (!N(p).replaceChildren || N(c)?.nodeType === 11) return 'no'; c == null ? N(p).replaceChildren() : N(p).replaceChildren(N(c)); },
    setTextContent: (n, t) => { N(n).textContent = t; }, normalize: (n) => { N(n).normalize(); },
    clone: (n, hondo) => { const c = N(n).cloneNode(hondo); const antes = nodos.length; apuntar(c); return antes + ':' + nodos.length; },
    adopt: (d, n) => { nodos[d].adoptNode(N(n)); },
    splitText: (n, i) => { if (!N(n).splitText) return 'no'; const c = N(n).splitText(i); apuntar(c); },
    replaceData: (n, i, k, t) => { if (!N(n).replaceData) return 'no'; N(n).replaceData(i, k, t); },
    substringData: (n, i, k) => { if (!N(n).substringData) return 'no'; return N(n).substringData(i, k); },
    setAttribute: (n, a, v) => { if (!N(n).setAttribute) return 'no'; N(n).setAttribute(a, v); },
    removeAttribute: (n, a) => { if (!N(n).setAttribute) return 'no'; N(n).removeAttribute(a); },
    toggleAttribute: (n, a, f) => { if (!N(n).setAttribute) return 'no'; return String(f === null ? N(n).toggleAttribute(a) : N(n).toggleAttribute(a, f)); },
    setAttributeNS: (n, u, a) => { if (!N(n).setAttribute) return 'no'; N(n).setAttributeNS(u, a, 'v'); },
    attachShadow: (n) => { if (!N(n).attachShadow) return 'no'; apuntar(N(n).attachShadow({ mode: 'open' })); },
    byId: (id) => ref(d0.getElementById(id)),
    compare: (a, b) => { const v = N(a).compareDocumentPosition(N(b)); return v & 1 ? 'aparte' : String(v); },
    equal: (a, b) => String(N(a).isEqualNode(N(b))),
    info: (n) => { const x = N(n); return [x.nodeName, x.nodeType, x.isConnected, ref(x.parentNode), ref(x.getRootNode()), ref(x.getRootNode({ composed: true })), x.ownerDocument === null || numero.has(x.ownerDocument) ? ref(x.ownerDocument) : 'otro', JSON.stringify(x.textContent)].join(' '); },
  };
  return programa.map(([que, ...args]) => {
    let r;
    try { r = pasos[que](...args) ?? ''; } catch (e) { r = '!' + e.name + ': ' + e.message.replace(/^Failed to execute '\\w+' on '\\w+': /, ''); }
    const registros = observador.takeRecords();
    // Los textos que crea textContent también se numeran.
    for (const m of registros) for (const n of m.addedNodes) apuntar(n);
    for (const m of registros) r += '\\n' + (m.type === 'childList' ? ['hijos', ref(m.target), '+' + [...m.addedNodes].map(ref), '-' + [...m.removedNodes].map(ref), ref(m.previousSibling), ref(m.nextSibling)].join(' ')
      : m.type === 'attributes' ? ['atributo', ref(m.target), m.attributeName, m.attributeNamespace ?? '', JSON.stringify(m.oldValue)].join(' ') : ['texto', ref(m.target), JSON.stringify(m.oldValue)].join(' '));
    // Rust no puede guardar un sustituto suelto: en su lugar pone U+FFFD.
    return r.toWellFormed().replace(/\\\\ud[89a-f]../g, '\ufffd');
  });
}`;

const lista = Array.from({ length: programas }, (_, i) => programa(i + 1));
const salida = [];
for (let i = 0; i < lista.length; i += 40) salida.push(...await evaluar(`${JSON.stringify(lista.slice(i, i + 40))}.map(${EJECUTAR})`));
const destino = join(dirname(fileURLToPath(import.meta.url)), '../crates/dom/tests/datos/operaciones.json');
mkdirSync(dirname(destino), { recursive: true });
writeFileSync(destino, '[\n' + lista.map((p, i) => JSON.stringify(p.map((paso, j) => [paso, salida[i][j]]))).join(',\n') + '\n]\n');
console.log(`${lista.length} programas, ${lista.length * lista[0].length} pasos en ${destino}`);
