// Qué hace Chromium con las fuentes que trae la página: cuál de las reglas `@font-face` de una familia elige y cuándo finge la negrita o la cursiva.
//
//   node herramientas/fuentes_pagina.mjs > crates/font/tests/datos/chromium-pagina.json
//
// En `reglas`, todas usan `faro-test.ttf`. Para saber cuál se ha elegido, cada una tiene un `size-adjust` distinto: 100 %, 90 %, 80 %… Que la
// letra esté engordada o inclinada se ve en los píxeles. Cada fila es `[reglas, peticiones]`:
//
//   regla       [font-weight, font-style, font-stretch]
//   petición    [peso, estilo, anchura, regla elegida, 1 si está engordada, 1 si está inclinada]
//
// En `ejes` hay una sola regla con `faro-variable.ttf`, donde la anchura de cada letra dice el valor de un eje. Cada fila es
// `[regla, petición, anchuras de a, b, c, d y e en milésimas de em]`. Las claves de la regla y la petición son w, i y st (peso, estilo y anchura), fv
// (`font-variation-settings`), sa (`size-adjust`), s (tamaño) y o (`font-optical-sizing`).
//
// En `colores`, lo que ocupa cada letra de las fuentes en color y de qué color son unos puntos: `[fuente, letra, tamaño, escala, caja, colores]`. La
// caja, en píxeles y con el lápiz en el origen, es [izquierda, arriba, derecha, abajo], y cada color, [x, y, rojo, verde, azul, opacidad]. El texto es
// negro.
//
// En `signos`, lo que miden dos signos de puntuación seguidos, en centésimas de em: `[fuente, font-feature-settings, primer carácter, anchuras]`, una
// por cada segundo carácter de la lista `pares`.
import { readFileSync } from 'node:fs';
import { abrir } from './fuentes_chromium.mjs';

const PESOS = [100, 300, 400, 450, 500, 550, 599, 600, 700, 900];
const ESTILOS = ['normal', 'italic', 'oblique 5deg', 'oblique 14deg', 'oblique 20deg', 'oblique -10deg'];
// Las que tienen palabra propia: el lienzo no entiende otras.
const ANCHURAS = [50, 62.5, 75, 87.5, 100, 112.5, 125, 150, 200];
const R = (peso = 400, estilo = 'normal', anchura = '100%') => [String(peso), estilo, anchura];

// Una sola regla: lo que se finge.
const solas = [];
for (const peso of [100, 400, 500, 599, 600, 700, 900, '100 400', '100 900', '400 700', '700 900', '500 599']) solas.push([R(peso)]);
for (const estilo of ['italic', 'oblique', 'oblique 5deg', 'oblique 20deg', 'oblique 0deg 20deg', 'oblique 0deg 0deg', 'oblique -20deg 0deg']) solas.push([R(400, estilo)]);
const deUna = PESOS.flatMap((p) => ['normal', 'italic'].map((e) => [p, e, 100])).concat(ESTILOS.map((e) => [400, e, 100]));

// Varias: cuál se elige. No hay tramos que se solapen, porque ahí Chromium se queda con la que salga antes de una tabla hash.
const varias = [
  [[R(400), R(700)], PESOS.map((p) => [p, 'normal', 100])],
  [[R(700), R(400), R(400)], PESOS.map((p) => [p, 'normal', 100])],
  [[R('100 400'), R('600 900')], PESOS.map((p) => [p, 'normal', 100])],
  [[R('100 300'), R('500 550'), R(800)], PESOS.map((p) => [p, 'normal', 100])],
  [[R(400), R(400, 'italic'), R(700)], PESOS.flatMap((p) => ESTILOS.map((e) => [p, e, 100]))],
  [[R(400), R(400, 'oblique 0deg 10deg'), R(400, 'oblique 15deg 30deg')], ESTILOS.concat('oblique 12deg', 'oblique 40deg', 'oblique 1deg').map((e) => [400, e, 100])],
  [[R(400, 'oblique -20deg -10deg'), R(400, 'italic')], ESTILOS.concat('oblique -15deg', 'oblique -30deg').map((e) => [400, e, 100])],
  [[R(400, 'normal', '75%'), R(400, 'normal', '100%'), R(700, 'normal', '125%')], ANCHURAS.flatMap((a) => [400, 700].map((p) => [p, 'normal', a]))],
  [[R(400, 'normal', '50% 80%'), R(400, 'normal', '110% 150%')], ANCHURAS.map((a) => [400, 'normal', a])],
];

const casos = [...solas.map((reglas) => [reglas, deUna]), ...varias];

// Los ejes de una fuente variable.
const uno = (clave, valores) => valores.map((valor) => ({ [clave]: valor }));
const ejes = [
  ...[{}, { w: '100 900' }, { w: '300 500' }, { w: '1 1000' }, { w: '700' }].map((regla) => [regla, uno('w', [1, 100, 350, 400, 600, 900, 1000])]),
  ...[{}, { st: '75% 125%' }, { st: '50% 200%' }, { st: '80%' }].map((regla) => [regla, uno('st', [50, 75, 100, 112.5, 150, 200])]),
  ...['normal', 'italic', 'oblique 0deg 20deg', 'oblique -20deg 20deg', 'oblique 10deg', 'oblique -10deg', 'oblique 0deg 0deg']
    .map((i) => [{ i }, uno('i', ['normal', ...ESTILOS.slice(1), 'oblique 40deg'])]),
  ...[{}, { sa: 50 }].map((regla) => [regla, [...uno('s', [7, 10, 14, 25.5, 50, 100, 120]), { s: 50, o: 'none' }, { s: 50, o: 'none', fv: "'opsz' 20" }]]),
  ...[{}, { fv: "'wght' 300, 'FARO' 20" }, { fv: "'opsz' 90, 'wdth' 60", w: '100 900', st: '75% 125%' }].map((regla) => [regla, [
    {}, { w: 700 }, { st: 125 }, { fv: "'wght' 650, 'FARO' 80" }, { fv: "'FARO' -5, 'opsz' 1000, 'nada' 3" }, { fv: "'wdth' 90, 'wdth' 110, 'slnt' -20", i: 'italic' },
  ]]),
];

// Fuentes en color.
const colores = [];
for (const letra of 'AB') for (const [tamaño, escala] of [[20, 1], [50, 1], [30, 2]]) colores.push(['faro-capas', letra, tamaño, escala]);
for (const letra of 'ABCD') for (const [tamaño, escala] of [[10, 1], [20, 1], [21, 1], [40, 1], [60, 1], [15, 2], [20, 2], [30, 2]]) colores.push(['faro-imagenes', letra, tamaño, escala]);

function pintar(casos) {
  const [ancho, alto, x0, y0] = [200, 200, 40, 140];
  const lienzo = document.createElement('canvas'), ctx = lienzo.getContext('2d', { willReadFrequently: true });
  [lienzo.width, lienzo.height] = [ancho, alto];
  return casos.map(([fuente, letra, tamaño, escala]) => {
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.clearRect(0, 0, ancho, alto);
    ctx.setTransform(escala, 0, 0, escala, x0, y0);
    ctx.font = `${tamaño}px ${fuente}`;
    ctx.fillText(letra, 0, 0);
    const { data } = ctx.getImageData(0, 0, ancho, alto);
    const opaco = (x, y) => data[(y * ancho + x) * 4 + 3] > 127;
    const [xs, ys] = [[], []];
    for (let y = 0; y < alto; y++) for (let x = 0; x < ancho; x++) if (opaco(x, y)) { xs.push(x); ys.push(y); }
    const caja = xs.length ? [Math.min(...xs) - x0, Math.min(...ys) - y0, Math.max(...xs) + 1 - x0, Math.max(...ys) + 1 - y0] : [];
    const em = tamaño * escala;
    const puntos = [[0.1, 0.7], [0.45, 0.5], [0.1, 0.3], [0.45, 0.3]].map(([x, y]) => {
      const [px, py] = [Math.floor(x * em), Math.floor(-y * em)];
      return [px, py, ...data.slice(((py + y0) * ancho + px + x0) * 4, ((py + y0) * ancho + px + x0) * 4 + 4)];
    });
    return [fuente, letra, tamaño, escala, caja, puntos];
  });
}

// Puntuación china.
const pares = [...'漢a 「（“」）”、。・：\u3000'];
const signos = ['faro-signos', 'faro-signos-chws'].flatMap((fuente) => ['normal', '"halt" 0', '"halt" 1', '"chws" 0'].map((rasgos) => [fuente, rasgos]));

function medirSignos(casos, pares) {
  const div = document.createElement('div');
  document.body.append(div);
  return casos.flatMap(([fuente, rasgos]) => pares.map((primero) => {
    div.style.cssText = `position:absolute;white-space:pre;font:100px ${fuente};font-feature-settings:${rasgos}`;
    return [fuente, rasgos, primero, pares.map((segundo) => { div.textContent = primero + segundo; return Math.round(div.getBoundingClientRect().width); })];
  }));
}

async function medirEjes(casos) {
  const div = document.createElement('div');
  div.style.cssText = 'position:absolute;white-space:pre';
  div.innerHTML = [...'abcde'].map((letra) => `<span style="display:inline-block">${letra}</span>`).join('');
  document.body.append(div);
  return casos.flatMap(([regla, peticiones], i) => peticiones.map((p) => {
    const tamaño = p.s ?? 100;
    div.style.font = `${p.i ?? 'normal'} ${p.w ?? 400} ${tamaño}px V${i}`;
    div.style.fontStretch = `${p.st ?? 100}%`;
    div.style.fontVariationSettings = p.fv ?? 'normal';
    div.style.fontOpticalSizing = p.o ?? 'auto';
    return [regla, p, [...div.children].map((letra) => Math.round(letra.getBoundingClientRect().width / tamaño * 1000))];
  }));
}

async function medir(casos) {
  const lienzo = document.createElement('canvas'), ctx = lienzo.getContext('2d', { willReadFrequently: true });
  [lienzo.width, lienzo.height] = [260, 260];
  // La x llena el cuadrado de la base a la mitad del em: sus esquinas dicen si está más gorda o inclinada.
  const div = document.createElement('div');
  div.style.cssText = 'position:absolute;font-size:100px;white-space:pre';
  div.textContent = 'x';
  document.body.append(div);
  const salida = [];
  for (const [i, [reglas, peticiones]] of casos.entries()) {
    salida.push([reglas, peticiones.map(([peso, estilo, anchura]) => {
      div.style.font = `${estilo} ${peso} 100px F${i}`;
      div.style.fontStretch = `${anchura}%`;
      const ancho = div.getBoundingClientRect().width;
      ctx.clearRect(0, 0, 260, 260);
      ctx.font = `${estilo} ${peso} 100px F${i}`;
      ctx.fontStretch = { 50: 'ultra-condensed', 62.5: 'extra-condensed', 75: 'condensed', 87.5: 'semi-condensed', 100: 'normal', 112.5: 'semi-expanded',
        125: 'expanded', 150: 'extra-expanded', 200: 'ultra-expanded' }[anchura];
      ctx.fillText('x', 80, 180);
      const { data } = ctx.getImageData(0, 0, 260, 260);
      const fila = (y) => { const x = [...Array(260).keys()].filter((x) => data[(y * 260 + x) * 4 + 3] > 128); return [Math.min(...x), Math.max(...x) + 1]; };
      const [abajo, arriba] = [fila(175), fila(145)];
      // Con la anchura del texto en pantalla se sabe la regla; con la del lienzo, que usa la misma, lo que se ha fingido.
      const lleno = abajo[1] - abajo[0];
      return [peso, estilo, anchura, Math.round((100 - ancho) / 10), +(lleno > ctx.measureText('x').width + 1.5), +(Math.abs(arriba[0] - abajo[0]) > 2)];
    })]);
  }
  return salida;
}

const enBase64 = (nombre) => readFileSync(new URL(`../crates/font/tests/datos/${nombre}`, import.meta.url)).toString('base64');
const regla = (familia, fuente, descriptores) => `@font-face{font-family:${familia};src:url(data:font/ttf;base64,${fuente});${descriptores}}`;
const [fija, variable] = [enBase64('faro-test.ttf'), enBase64('faro-variable.ttf')];
const hoja = [
  ...casos.flatMap(([reglas], i) => reglas.map(([peso, estilo, anchura], k) =>
    regla(`F${i}`, fija, `font-weight:${peso};font-style:${estilo};font-stretch:${anchura};size-adjust:${100 - 10 * k}%`))),
  ...ejes.map(([r], i) => regla(`V${i}`, variable, `font-weight:${r.w ?? 400};font-style:${r.i ?? 'normal'};font-stretch:${r.st ?? '100%'};size-adjust:${r.sa ?? 100}%`
    + (r.fv ? `;font-variation-settings:${r.fv}` : ''))),
  ...['faro-capas', 'faro-imagenes', 'faro-signos', 'faro-signos-chws'].map((nombre) => regla(nombre, enBase64(`${nombre}.ttf`), '')),
];
const { escribir, evaluar, cerrar } = await abrir();
try {
  await escribir(`<style>${hoja.join('\n')}</style><body>`);
  await evaluar('async () => { await Promise.all([...document.fonts].map((f) => f.load())); }');
  const filas = (lista) => `[\n${lista.map((fila) => JSON.stringify(fila)).join(',\n')}\n]`;
  console.log(`{"reglas":${filas(await evaluar(medir, casos))},\n"ejes":${filas(await evaluar(medirEjes, ejes))},`);
  console.log(`"colores":${filas(await evaluar(pintar, colores))},`);
  console.log(`"pares":${JSON.stringify(pares.join(''))},\n"signos":${filas(await evaluar(medirSignos, signos, pares))}}`);
} finally { await cerrar(); }
