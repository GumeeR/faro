// Guion que corre dentro de una página y devuelve la geometría de todo lo que contiene. Lo usan el oráculo y `layout-azar.mjs`.
// La forma de este JSON se explica en docs/PRUEBAS.md.
export const GEOMETRIA = `(() => {
  const r2 = (v) => Math.round(v * 1000) / 1000, r = (b) => [r2(b.x), r2(b.y), r2(b.width), r2(b.height)];
  const ruta = (e) => { const p = []; for (; e && e.nodeType === 1; e = e.parentElement) {
    let i = 1; for (let s = e.previousElementSibling; s; s = s.previousElementSibling) i++;
    p.unshift(e.localName + ':' + i); } return p.join('>'); };
  const FUERA = ['SCRIPT', 'STYLE', 'LINK', 'META', 'TITLE', 'TEMPLATE', 'BASE'], cajas = [], textos = [], indice = new Map();
  for (const e of document.querySelectorAll('body, body *')) {
    if (FUERA.includes(e.tagName)) continue;
    const b = e.getBoundingClientRect(), partes = [...e.getClientRects()], c = { ruta: ruta(e), id: e.id || undefined, x: r2(b.x), y: r2(b.y), w: r2(b.width), h: r2(b.height) };
    if (partes.length !== 1) c.rects = partes.map(r);
    if (e.offsetParent !== undefined) { c.off = [e.offsetLeft, e.offsetTop, e.offsetWidth, e.offsetHeight]; if (e.offsetParent) c.padre = ruta(e.offsetParent); }
    c.cli = [e.clientLeft, e.clientTop, e.clientWidth, e.clientHeight];
    if (getComputedStyle(e).overflowX !== 'visible') c.scr = [e.scrollWidth, e.scrollHeight];
    indice.set(e, cajas.length); cajas.push(c);
  }
  const w = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  while (w.nextNode()) { const t = w.currentNode, g = document.createRange(); if (FUERA.includes(t.parentNode.tagName)) continue;
    g.selectNodeContents(t); const partes = [...g.getClientRects()].map(r); if (!partes.length) continue;
    let n = 0; for (let s = t.previousSibling; s; s = s.previousSibling) n++;
    textos.push({ ruta: ruta(t.parentElement), n, rects: partes }); }
  const puntos = { x0: 5, dx: 45, nx: 9, y0: 5, dy: 33, ny: 9, caja: [] };
  // Un punto a menos de un píxel del borde de algo no dice nada: ahí cada navegador redondea a su manera. Se apunta con un -2.
  const quien = (x, y) => indice.get(document.elementFromPoint(x, y)) ?? -1;
  for (let j = 0; j < puntos.ny; j++) for (let i = 0; i < puntos.nx; i++) {
    const x = puntos.x0 + i * puntos.dx, y = puntos.y0 + j * puntos.dy, q = quien(x, y);
    puntos.caja.push([[-1, -1], [1, -1], [-1, 1], [1, 1]].every(([a, b]) => quien(x + a, y + b) === q) ? q : -2);
  }
  const d = document.documentElement;
  return { ancho: innerWidth, alto: innerHeight, scrollW: d.scrollWidth, scrollH: d.scrollHeight, cajas, textos, puntos };
})()`;
