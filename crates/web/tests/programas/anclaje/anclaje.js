// Lo que comparten los programas de anclaje.
document.head.append(Object.assign(document.createElement('style'), { textContent: `
  body { margin: 0; font: 16px/20px Arial }
  .caja { width: 300px; height: 200px; overflow: auto; position: relative }
  .f { height: 50px }` }));
const fotograma = () => new Promise((ok) => requestAnimationFrame(() => ok()));
const pausa = (ms) => new Promise((ok) => setTimeout(ok, ms));
/** Unas filas de 50 px, con su número de identificador: `<div class=f id=x0>`… */
const filas = (n, id = 'x', mas = '') => Array.from({ length: n }, (_, i) => `<div class=f id=${id}${i} ${mas}>${i}</div>`).join('');
/** Un elemento por su identificador. */
const $ = (id) => document.getElementById(id);
const estilo = (id, css) => () => { $(id).style.cssText += ';' + css; };
/** Una caja con barra nueva, `#c`, con `dentro`, y desplazada. Hace cada cosa y apunta por dónde va después de cada una. Lo que hay en `#a` mide `alto`. */
const caso = (nombre, dentro, cuanto, ...pasos) => {
  const sitio = document.createElement('div');
  sitio.innerHTML = `<div class=caja id=c>${dentro}</div>`;
  document.body.append(sitio);
  $('c').scrollTop = cuanto;
  const por = [$('c').scrollTop];
  for (const paso of pasos) { paso(); por.push($('c').scrollTop); }
  log(nombre + ':', por.join(' → '));
  sitio.remove();
};
/** Hace crecer o encoger algo. */
const alto = (id, px) => estilo(id, `height: ${px}px`);
