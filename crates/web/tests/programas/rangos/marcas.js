// Deja un rango en cada punto de los nodos que se le digan, y después de cambiar el documento dice dónde ha ido a parar cada uno.
const largo = (n) => (n.nodeType === 3 || n.nodeType === 8 ? n.length : n.childNodes.length);
const nombre = (n) => (n.nodeType === 3 ? JSON.stringify(n.data) : n.nodeType === 1 ? n.localName + (n.id ? '#' + n.id : '') : n.nodeName);
const punto = (n, i) => `${nombre(n)}:${i}`;
const donde = (r) => { const a = punto(r.startContainer, r.startOffset), b = punto(r.endContainer, r.endOffset); return a === b ? a : `${a}..${b}`; };
const rango = (a, i, b = a, j = i) => { const r = document.createRange(); r.setStart(a, i); r.setEnd(b, j); return r; };
const marcar = (...nodos) => nodos.flatMap((n) => Array.from({ length: largo(n) + 1 }, (_, i) => [punto(n, i), rango(n, i)]));
const contar = (marcas) => { for (const [antes, r] of marcas) log(antes, '→', donde(r)); };
// Una caja nueva dentro del documento.
const caja = (html, id = 'caja') => { const d = document.createElement('div'); d.id = id; d.innerHTML = html; document.body.append(d); return d; };
const elemento = (etiqueta, texto) => { const e = document.createElement(etiqueta); if (texto !== undefined) e.textContent = texto; return e; };
