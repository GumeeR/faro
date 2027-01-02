// Mide en Chromium la altura de una línea y las unidades `ex`, `cap`, `ch` e `ic` de las familias del equipo.
//
//   node herramientas/fuentes_medidas.mjs > crates/font/tests/datos/chromium-medidas.json
//
// Cada fila es `[familia, [tamaños], [[altura de la línea, línea base, ex, cap, ch, ic], …]]`, en píxeles.
import { abrir, familias, imprimir } from './fuentes_chromium.mjs';

// Todos los tamaños habituales en las familias que más se usan, y unos pocos que dan medios píxeles en las demás.
const TODOS = [6, 8, 9, 10, 11, 12, 12.5, 13, 13.3333, 14, 14.4, 15, 15.2, 16, 17, 17.6, 18, 19, 20, 21.28, 22, 24, 25.6, 28, 30, 32, 36, 40, 48, 56, 64, 72, 96, 128];
const POCOS = [10, 13.3333, 16, 37.7];
const GENERICAS = ['serif', 'sans-serif', 'monospace', 'cursive', 'fantasy', 'system-ui', 'math'];
const FRECUENTES = ['Arial', 'Helvetica', 'Helvetica Neue', 'Times', 'Times New Roman', 'Courier', 'Courier New', 'Georgia', 'Verdana', 'Menlo', 'Monaco', 'Tahoma', 'Trebuchet MS', 'Apple Color Emoji'];

function medir(casos) {
  document.body.innerHTML = '<div style="position:absolute"><span style="display:inline-block;height:0"></span></div>';
  const linea = document.body.firstChild, marca = linea.firstChild;
  return casos.map(([familia, tamaños]) => [familia, tamaños, tamaños.map((tamaño) => {
    linea.style.font = `${tamaño}px ${familia}`;
    const { top, height } = linea.getBoundingClientRect();
    const fila = [height, marca.getBoundingClientRect().top - top];
    // Con cien unidades se ven las centésimas que se pierden al redondear a 1/64 de píxel.
    for (const unidad of ['ex', 'cap', 'ch', 'ic']) {
      marca.style.width = `100${unidad}`;
      fila.push(+(marca.getBoundingClientRect().width / 100).toFixed(5));
    }
    marca.style.width = '0';
    return fila;
  })]);
}

const casos = GENERICAS.map((g) => [g, TODOS]);
for (const f of familias()) casos.push([`"${f}"`, FRECUENTES.includes(f) ? TODOS : POCOS]);
const { evaluar, cerrar } = await abrir();
try { imprimir(await evaluar(medir, casos)); } finally { await cerrar(); }
