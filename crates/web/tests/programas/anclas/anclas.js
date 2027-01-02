// Lo que comparten los programas de cajas ancladas: dónde está cada una, vista desde su escenario.
const $ = (id) => document.getElementById(id);
const estilo = document.createElement('style');
estilo.textContent = `
body { margin: 0; }
.sitio { position: relative; width: 300px; height: 200px; margin: 120px; }
.a { position: absolute; left: 100px; top: 80px; width: 40px; height: 20px; anchor-name: --a; padding: 0; border: 0; }
.t { position: absolute; position-anchor: --a; width: 20px; height: 30px; margin: 0; padding: 0; border: 0; inset: auto; overflow: hidden; }
.barra { overflow: auto; }
.alto { width: 1px; height: 900px; }`;
document.head.append(estilo);
const fotograma = () => new Promise((ok) => requestAnimationFrame(() => setTimeout(ok)));
/** Pone algo en un escenario nuevo, que se queda solo. */
const pon = (html, mas = '', clase = '') => {
  document.querySelector('.sitio')?.remove();
  const sitio = document.createElement('div');
  sitio.className = 'sitio ' + clase;
  sitio.style.cssText = mas;
  sitio.innerHTML = html;
  document.body.append(sitio);
  return sitio;
};
const redondo = (v) => Math.round(v * 100) / 100;
/** Esquina y tamaño de una caja, desde la esquina del escenario. */
const caja = (e = $('t')) => {
  const r = e.getBoundingClientRect(), s = document.querySelector('.sitio').getBoundingClientRect();
  return `${redondo(r.x - s.x)},${redondo(r.y - s.y)} ${redondo(r.width)}x${redondo(r.height)}`;
};
/** Se ve su centro. */
const visible = (e = $('t')) => {
  const r = e.getBoundingClientRect();
  return document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2) === e;
};
