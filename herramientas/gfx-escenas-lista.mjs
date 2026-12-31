// La lista de escenas que dibuja `gfx-escenas.mjs`. Cada una es una función que usa la API de canvas; los números que la
// acompañan son la diferencia que se admite con Chromium: `media` y `max`, en niveles de 255. Donde el grupo dice otra cosa
// que la escena, manda la escena; las que se apartan por algo distinto de los bordes lo explican en `nota`.

const r4 = (v) => (typeof v === 'number' ? Math.round(v * 1e4) / 1e4 : v);

/** Apunta las llamadas de una función de dibujo. */
function grabar(dibujar) {
  const ops = []; let objetos = 0;
  const cod = (v) => (Array.isArray(v) ? v.map(cod) : v && v.referencia !== undefined ? { ref: v.referencia } : r4(v));
  const crean = new Set(['createLinearGradient', 'createRadialGradient', 'createConicGradient', 'createPattern']);
  dibujar(new Proxy({}, {
    get: (_, metodo) => (...args) => {
      if (!crean.has(metodo)) { ops.push([metodo, ...args.map(cod)]); return undefined; }
      const ref = objetos++;
      ops.push(['crear', ref, metodo, ...args.map(cod)]);
      return new Proxy({}, { get: (_, m) => (m === 'referencia' ? ref : (...b) => void ops.push(['llamar', ref, m, ...b.map(cod)])) });
    },
    set: (_, propiedad, valor) => { ops.push(['poner', propiedad, cod(valor)]); return true; },
  }));
  return ops;
}

export const ESCENAS = [];
let grupo = '', porDefecto = {};
/** Empieza un grupo: `defecto` son las opciones de sus escenas. */
const abrir = (nombre, defecto) => { grupo = nombre; porDefecto = defecto; };
/** Añade una escena. `fina` pide además la versión promediada y dice cuánto puede apartarse de ella. */
function escena(nombre, opciones, dibujar) {
  if (typeof opciones === 'function') [opciones, dibujar] = [{}, opciones];
  const { w = 40, h = 40, media, max, fina, nota } = { ...porDefecto, ...opciones };
  ESCENAS.push({ nombre: `${grupo}/${nombre}`, w, h, media, max, ...(fina ? { fina } : {}), ...(nota ? { nota } : {}), ops: grabar(dibujar) });
}

/** Azar reproducible, para figuras irregulares. */
function azar(semilla) { let s = semilla; return () => ((s = (s * 1103515245 + 12345) & 0x7fffffff) / 0x7fffffff); }

const imagen = (w, h, pixel) => ({ w, h, hex: Array.from({ length: w * h }, (_, i) => pixel(i % w, Math.floor(i / w))
  .map((v) => Math.round(v).toString(16).padStart(2, '0')).join('')).join('') });
const dado = azar(7);
export const IMAGENES = {
  // Cuatro colores planos con una esquina transparente.
  bandera: imagen(4, 4, (x, y) => (x < 2 ? (y < 2 ? [220, 40, 40, 255] : [40, 160, 60, 255]) : y < 2 ? [40, 80, 200, 255] : [250, 210, 40, 0])),
  // Suave, para ver si la interpolación hace escalones.
  rampa: imagen(8, 6, (x, y) => [x * 36, y * 51, 255 - x * 30, 255]),
  // Alfa variable y colores que cambian a cada píxel.
  ruido: imagen(16, 16, () => [dado() * 255, dado() * 255, dado() * 255, dado() * 255]),
  // Detalle fino: rayas y cuadros que desaparecen al reducir.
  detalle: imagen(48, 48, (x, y) => (y < 24 ? (x % 2 ? [255, 255, 255, 255] : [0, 0, 0, 255])
    : ((x >> 2) + (y >> 2)) % 2 ? [255, 120, 0, 255] : [0, 60, 255, 255])),
  // Medidas impares, que complican la reducción a la mitad.
  impar: imagen(21, 13, (x, y) => [x * 12, y * 20, (x * y) % 256, 255]),
};
const img = (nombre) => ({ img: nombre });

// ---------------------------------------------------------------------------------------------- figuras comunes
const poligono = (c, puntos) => { c.beginPath(); puntos.forEach(([x, y], i) => (i ? c.lineTo(x, y) : c.moveTo(x, y))); c.closePath(); };
const estrella = (c, cx, cy, r, puntas = 5, salto = 2, giro = -Math.PI / 2) => poligono(c, Array.from({ length: puntas }, (_, i) => {
  const a = giro + (i * salto * 2 * Math.PI) / puntas; return [cx + r * Math.cos(a), cy + r * Math.sin(a)]; }));
const disco = (c, x, y, r) => { c.beginPath(); c.arc(x, y, r, 0, 2 * Math.PI); };
const linea = (c, ...puntos) => { c.beginPath(); puntos.forEach(([x, y], i) => (i ? c.lineTo(x, y) : c.moveTo(x, y))); };
/** La «g» de Georgia a 1000 unidades por em, con la y hacia abajo: curvas cuadráticas pequeñas y contornos interiores. */
const LETRA = 'M448 -50Q467 -31 479 -8Q490 16 490 49Q490 87 471 118Q451 150 416 173Q381 196 335 209Q289 222 236 222Q138 222 86 190Q34 158 34 109Q34 70 64 40Q94 11 155 -8L155 -12Q113 -22 91 -45Q69 -68 69 -96Q69 -122 91 -148Q113 -174 155 -196L155 -200Q107 -218 81 -254Q54 -290 54 -335Q54 -402 105 -444Q155 -485 239 -485Q271 -485 299 -479Q327 -473 349 -463L506 -463L506 -414L413 -414L412 -410Q424 -394 430 -374Q436 -354 436 -332Q436 -269 386 -229Q335 -188 257 -188Q240 -188 222 -190Q204 -192 190 -195Q170 -184 158 -168Q146 -152 146 -134Q146 -111 170 -101Q194 -91 253 -90Q309 -89 346 -84Q383 -79 408 -72Q428 -67 448 -50ZM348 -333Q348 -391 322 -423Q296 -454 245 -454Q194 -454 168 -423Q142 -391 142 -335Q142 -279 168 -249Q194 -219 246 -219Q297 -219 323 -249Q348 -279 348 -333ZM409 81Q409 50 395 31Q381 13 353 7Q337 4 305 2Q273 0 216 -1Q165 13 140 38Q115 64 115 101Q115 143 151 166Q186 189 246 189Q320 189 365 159Q409 129 409 81Z';
const letra = (c, x, y, t) => { const k = t / 1000; c.beginPath();
  for (const [, op, resto] of LETRA.matchAll(/([MLQZ])([^MLQZ]*)/g)) {
    const n = resto.trim().split(/ +/).map((v, i) => r4((i % 2 ? y : x) + Number(v) * k));
    if (op === 'M') c.moveTo(...n); else if (op === 'L') c.lineTo(...n); else if (op === 'Q') c.quadraticCurveTo(...n); else c.closePath(); } };
/** Un fondo con colores, transparencias y zonas vacías, para ver qué hace cada mezcla. */
const fondo = (c) => { c.fillStyle = '#d03030'; c.fillRect(0, 0, 14, 40); c.fillStyle = 'rgba(40,200,90,0.6)'; c.fillRect(14, 0, 13, 40);
  const g = c.createLinearGradient(0, 0, 0, 40); g.addColorStop(0, '#ffffff'); g.addColorStop(1, '#000000'); c.fillStyle = g; c.fillRect(0, 26, 27, 8); };

// ---------------------------------------------------------------------------------------------- relleno
abrir('relleno', { media: 0.8, max: 34, fina: [0.12, 4] });
escena('rect-entero', { media: 0, max: 0, fina: [0, 0] }, (c) => { c.fillStyle = '#336699'; c.fillRect(5, 6, 20, 11); });
escena('rect-fraccion', { media: 0.05, max: 2 }, (c) => { c.fillStyle = '#c04000'; c.fillRect(5.3, 6.7, 20.9, 11.45); c.fillRect(30.25, 2.5, 0.5, 30.75); });
escena('rect-diminuto', { media: 0.05, max: 2 }, (c) => { for (let i = 0; i < 6; i++) c.fillRect(3 + i * 6.13, 4 + i * 5.27, 0.15 + i * 0.17, 0.9 - i * 0.12); });
escena('rect-del-reves', { media: 0, max: 0, fina: [0, 0] }, (c) => { c.fillStyle = '#0a0'; c.fillRect(30, 30, -12, -20); });
escena('rect-alfa-solapado', { media: 0.4, max: 1, fina: false }, (c) => { c.fillStyle = 'rgba(255,0,0,0.5)'; c.fillRect(4, 4, 20, 20); c.fillStyle = 'rgba(0,0,255,0.3)'; c.fillRect(12, 12, 20, 20); c.fillStyle = 'rgba(0,255,0,0.004)'; c.fillRect(0, 0, 40, 40); });
escena('rect-fuera', { media: 0, max: 0, fina: [0, 0] }, (c) => { c.fillRect(-10, -10, 15, 15); c.fillRect(35, 35, 100, 100); c.fillRect(-1e6, 18, 2e6, 3); });
escena('triangulo', (c) => { c.fillStyle = '#804'; poligono(c, [[3.2, 35.7], [20.1, 2.4], [37.9, 30.3]]); c.fill(); });
escena('triangulo-fino', { max: 40 }, (c) => { poligono(c, [[1, 3], [39, 18.6], [39, 19.4]]); c.fill(); poligono(c, [[5, 39], [6, 25], [7, 39]]); c.fill(); });
escena('estrella-nonzero', (c) => { c.fillStyle = '#225588'; estrella(c, 20, 21, 18.5); c.fill('nonzero'); });
escena('estrella-evenodd', (c) => { c.fillStyle = '#225588'; estrella(c, 20, 21, 18.5); c.fill('evenodd'); });
escena('estrella-7-evenodd', { max: 75 }, (c) => { estrella(c, 20, 20, 19, 7, 3, 0.3); c.fill('evenodd'); });
escena('estrella-9-nonzero', { max: 55 }, (c) => { estrella(c, 20, 20, 19, 9, 4, 0.1); c.fill(); });
escena('cuadros-concentricos-nonzero', (c) => { c.beginPath(); c.rect(4.5, 4.5, 30, 30); c.rect(12.25, 12.25, 14, 14); c.fill(); });
escena('cuadros-concentricos-evenodd', (c) => { c.beginPath(); c.rect(4.5, 4.5, 30, 30); c.rect(12.25, 12.25, 14, 14); c.fill('evenodd'); });
escena('agujero-en-sentido-contrario', (c) => { c.beginPath(); c.rect(4, 4, 32, 32); c.moveTo(12.5, 12.5); c.lineTo(12.5, 27.5); c.lineTo(27.5, 27.5); c.lineTo(27.5, 12.5); c.closePath(); c.fill(); });
escena('pajarita', (c) => { poligono(c, [[3, 4], [37, 36], [37, 4], [3, 36]]); c.fill(); });
escena('disco', { max: 55 }, (c) => { c.fillStyle = '#3a7'; disco(c, 20, 20, 17.3); c.fill(); });
escena('discos-pequenos', { max: 75 }, (c) => { for (let i = 0; i < 9; i++) { disco(c, 6 + (i % 3) * 13.31, 6 + Math.floor(i / 3) * 13.17, 0.4 + i * 0.63); c.fill(); } });
escena('elipse-girada', { max: 70 }, (c) => { c.beginPath(); c.ellipse(20, 20, 18, 7.5, 0.6, 0, 2 * Math.PI); c.fill(); });
escena('porciones', { max: 50, fina: [0.12, 20], nota: 'en el centro se juntan tres figuras en un píxel, y cada una se compone como si fuera independiente' }, (c) => { for (const [i, color] of ['#e33', '#3a3', '#33e'].entries()) { c.fillStyle = color; c.beginPath(); c.moveTo(20, 20); c.arc(20, 20, 17, i * 2.2, i * 2.2 + 1.7); c.fill(); } });
escena('arco-antihorario', { max: 65 }, (c) => { c.beginPath(); c.arc(20, 20, 16, 0.4, 4, true); c.fill(); });
escena('bezier', { max: 70 }, (c) => { c.beginPath(); c.moveTo(4, 30); c.bezierCurveTo(0, -10, 40, 50, 36, 6); c.bezierCurveTo(30, 60, 10, 20, 4, 30); c.fill(); });
escena('cuadraticas', { max: 70 }, (c) => { c.beginPath(); c.moveTo(20, 3); c.quadraticCurveTo(40, 3, 36, 20); c.quadraticCurveTo(36, 44, 20, 35); c.quadraticCurveTo(-4, 38, 5, 20); c.quadraticCurveTo(2, 2, 20, 3); c.fill(); });
escena('curva-en-bucle', { max: 60, fina: [0.12, 9] }, (c) => { c.beginPath(); c.moveTo(3, 35); c.bezierCurveTo(60, -10, -20, -10, 37, 35); c.fill(); });
escena('letra', { max: 75 }, (c) => { letra(c, 8, 28, 48); c.fill(); });
escena('letras-pequenas', { w: 60, h: 24, max: 50 }, (c) => { [9, 11, 13, 16, 20].forEach((t, i) => { letra(c, 2 + i * 11.25, 16.3, t); c.fill(); }); });
escena('poligono-enredado', { max: 110, nota: 'docenas de cruces dentro de un mismo píxel' }, (c) => { const a = azar(3); poligono(c, Array.from({ length: 40 }, () => [a() * 40, a() * 40])); c.fill('evenodd'); });
escena('poligono-enredado-nonzero', { max: 105 }, (c) => { const a = azar(11); poligono(c, Array.from({ length: 25 }, () => [a() * 40, a() * 40])); c.fill(); });
escena('sin-cerrar', (c) => { linea(c, [4, 4], [36, 10], [20, 36]); c.moveTo(2, 38); c.lineTo(12, 38); c.lineTo(7, 28); c.fill(); });
escena('juntas-que-encajan', (c) => { c.beginPath(); for (let i = 0; i < 8; i++) c.rect(2.2 + i * 4.35, 5.5, 4.35, 25); c.fill(); });
escena('peine-diagonal', (c) => { c.beginPath(); for (let i = 0; i < 12; i++) { c.moveTo(i * 3.3, 2); c.lineTo(i * 3.3 + 1.2, 2); c.lineTo(i * 3.3 + 9.2, 38); c.lineTo(i * 3.3 + 8, 38); c.closePath(); } c.fill(); });
escena('girado', (c) => { c.translate(20, 20); c.rotate(0.35); c.fillStyle = '#06c'; c.fillRect(-13, -9, 26, 18); });
escena('estirado', { fina: [0.12, 6] }, (c) => { c.scale(6, 0.8); disco(c, 3.3, 25, 2.7); c.fill(); });
escena('inclinado', (c) => { c.transform(1, 0.3, -0.5, 1, 14, 0); c.fillRect(2, 4, 20, 24); });
escena('zoom-enorme', { max: 36 }, (c) => { c.setTransform(5000, 0, 0, 5000, -5e4 + 20, -5e4 + 20); disco(c, 10, 10.002, 0.002); c.fill(); c.beginPath(); c.arc(10, 11, 1, 0, 7); c.fill(); });
escena('lejos', (c) => { c.beginPath(); c.moveTo(-1e5, 20); c.lineTo(1e5, -1e5); c.lineTo(3e5, 1e5); c.fill(); });
escena('rect-redondeado', { max: 50 }, (c) => { c.beginPath(); c.roundRect(3.5, 5, 32, 28, [2, 14, 6, 20]); c.fill(); });
escena('color-con-alfa-en-curva', { media: 0.5, max: 18 }, (c) => { c.fillStyle = 'rgba(200,60,20,0.55)'; disco(c, 20, 20, 15.5); c.fill(); });
escena('alfa-global', { media: 0.3, max: 9, fina: false }, (c) => { c.globalAlpha = 0.3; c.fillStyle = '#208'; c.fillRect(3, 3, 20, 20); c.fillStyle = 'rgba(10,200,0,0.5)'; disco(c, 24, 24, 12); c.fill(); });

// ---------------------------------------------------------------------------------------------- trazo
abrir('trazo', { media: 1, max: 40, fina: [0.15, 5] });
const zigzag = (c) => linea(c, [5, 34], [13, 6], [20, 34], [24, 6], [36, 24]);
escena('grosores-verticales', { media: 0.45, max: 30, nota: 'por debajo de un píxel, Skia dibuja una línea de un píxel con menos alfa' }, (c) => { [0.25, 0.5, 0.75, 1, 1.5, 2.25, 3].forEach((g, i) => { c.lineWidth = g; linea(c, [3.5 + i * 5.3, 2], [3.5 + i * 5.3, 38]); c.stroke(); }); });
escena('finas-en-diagonal', { max: 45, nota: 'por debajo de un píxel, Skia dibuja una línea de un píxel con menos alfa' }, (c) => { [0.2, 0.5, 0.8, 1, 1.3].forEach((g, i) => { c.lineWidth = g; linea(c, [1, 3 + i * 7], [39, 9.5 + i * 7]); c.stroke(); }); });
for (const cap of ['butt', 'round', 'square']) escena(`extremo-${cap}`, cap === 'round' ? { max: 75 } : {}, (c) => { c.lineCap = cap; c.lineWidth = 7; linea(c, [8, 9], [31, 9]); c.stroke(); linea(c, [9, 32], [30, 21]); c.stroke(); });
for (const join of ['miter', 'round', 'bevel']) {
  escena(`union-${join}`, (c) => { c.lineJoin = join; c.lineWidth = 4.5; zigzag(c); c.stroke(); });
  escena(`union-${join}-cerrada`, join === 'round' ? { max: 60 } : {}, (c) => { c.lineJoin = join; c.lineWidth = 5; c.strokeStyle = '#850'; poligono(c, [[8, 30], [19, 8], [32, 31]]); c.stroke(); });
}
escena('limite-de-inglete', { fina: [0.15, 35], nota: 'cada trazo comparte píxeles con el siguiente' }, (c) => { c.lineWidth = 3; [1, 2, 4, 10].forEach((l, i) => { c.miterLimit = l; linea(c, [2 + i * 10, 36], [6 + i * 10, 14], [9 + i * 10, 36]); c.stroke(); }); });
escena('ida-y-vuelta', (c) => { c.lineWidth = 6; ['miter', 'round', 'bevel'].forEach((j, i) => { c.lineJoin = j; linea(c, [6, 7 + i * 13], [30, 7 + i * 13], [12, 7 + i * 13]); c.stroke(); }); });
escena('casi-colineal', (c) => { c.lineWidth = 8; linea(c, [3, 12], [20, 12.001], [37, 12]); c.stroke(); linea(c, [3, 29], [20, 29.6], [37, 29]); c.stroke(); });
escena('curva', { max: 70 }, (c) => { c.lineWidth = 3; c.beginPath(); c.moveTo(3, 33); c.bezierCurveTo(12, -20, 26, 60, 37, 6); c.stroke(); });
escena('curva-gruesa', (c) => { c.lineWidth = 12; c.beginPath(); c.moveTo(7, 33); c.bezierCurveTo(5, -5, 35, -5, 33, 33); c.stroke(); });
escena('mas-gruesa-que-su-radio', { max: 75 }, (c) => { c.lineWidth = 16; c.beginPath(); c.arc(20, 22, 5, 3.3, 6.1); c.stroke(); });
escena('cuspide', { max: 45 }, (c) => { c.lineWidth = 5; c.beginPath(); c.moveTo(6, 34); c.bezierCurveTo(34, 4, 6, 4, 34, 34); c.stroke(); });
escena('horquilla', { max: 50 }, (c) => { c.lineWidth = 6; c.beginPath(); c.moveTo(6, 12); c.bezierCurveTo(44, 12, 44, 16, 6, 16.5); c.stroke(); });
escena('circulo', { max: 50 }, (c) => { c.lineWidth = 3.5; c.strokeStyle = '#a03'; disco(c, 20, 20, 15); c.stroke(); });
escena('circulo-relleno-de-trazo', { max: 60, fina: [0.15, 55], nota: 'Skia deja un agujero en el centro, donde el borde interior se da la vuelta; canvas pide la unión' }, (c) => { c.lineWidth = 9; disco(c, 20, 20, 4); c.stroke(); });
escena('letra', { media: 1.09, max: 75 }, (c) => { c.lineWidth = 1.2; letra(c, 8, 28, 48); c.stroke(); });
escena('espiral', { max: 50 }, (c) => { c.lineWidth = 1.7; c.beginPath(); for (let i = 0; i < 160; i++) { const a = i / 8, r = 1 + i * 0.11; c.lineTo(20 + r * Math.cos(a), 20 + r * Math.sin(a)); } c.stroke(); });
escena('rect', { media: 0, max: 1, fina: [0.01, 1] }, (c) => { c.lineWidth = 3; c.strokeRect(5.5, 5.5, 20, 14); c.lineWidth = 1; c.strokeRect(10.5, 25.5, 25, 10); });
escena('rect-redondo', (c) => { c.lineWidth = 6; c.lineJoin = 'round'; c.strokeRect(8, 8, 22, 18); });
escena('rect-plano', { media: 0.1, max: 4 }, (c) => { c.lineWidth = 4; c.strokeRect(6, 6, 0, 20); c.strokeRect(14, 30, 20, 0); });
escena('rect-mas-fino-que-la-linea', (c) => { c.lineWidth = 10; c.strokeRect(12, 14, 5, 6); c.strokeRect(29, 10, 2, 20); });
escena('ancho-con-escala-desigual', { max: 50, fina: [0.15, 35], nota: 'los dos trazos se cruzan' }, (c) => { c.scale(3, 1); c.lineWidth = 3; linea(c, [2, 5], [11, 34]); c.stroke(); disco(c, 7, 20, 4); c.stroke(); });
escena('ancho-inclinado', (c) => { c.transform(1, 0, 0.9, 1, -8, 0); c.lineWidth = 6; c.strokeRect(8, 8, 14, 22); });
escena('camino-antes-de-transformar', (c) => { linea(c, [5, 30], [20, 8], [35, 30]); c.scale(1, 3); c.lineWidth = 2; c.stroke(); });
escena('escala-diminuta', { max: 60 }, (c) => { c.scale(0.001, 0.001); c.lineWidth = 4000; c.lineCap = 'round'; c.beginPath(); c.moveTo(8000, 30000); c.quadraticCurveTo(20000, -10000, 32000, 30000); c.stroke(); });
escena('escala-enorme', { max: 45 }, (c) => { c.scale(1000, 1000); c.lineWidth = 0.004; c.beginPath(); c.moveTo(0.006, 0.03); c.quadraticCurveTo(0.02, -0.01, 0.034, 0.03); c.stroke(); });
escena('subtrazados', { max: 50 }, (c) => { c.lineWidth = 2; c.beginPath(); for (let i = 0; i < 5; i++) { c.moveTo(4, 5 + i * 7); c.lineTo(20, 3 + i * 7); c.lineTo(36, 7 + i * 7); } c.stroke(); });
escena('puntos-sin-longitud', { max: 75 }, (c) => { c.lineWidth = 7; c.beginPath(); c.lineCap = 'round'; c.moveTo(8, 8); c.lineTo(8, 8); c.moveTo(20, 8); c.lineTo(28, 8); c.stroke(); c.beginPath(); c.lineCap = 'square'; c.moveTo(8, 28); c.closePath(); c.moveTo(20, 28); c.lineTo(28, 28); c.stroke(); });
escena('con-alfa-no-se-dobla', { media: 0.6, max: 22 }, (c) => { c.strokeStyle = 'rgba(0,0,200,0.4)'; c.lineWidth = 8; linea(c, [5, 8], [35, 30], [35, 8], [5, 30]); c.stroke(); });
escena('guiones', { media: 0.3, max: 12 }, (c) => { c.lineWidth = 3; c.setLineDash([6, 3]); linea(c, [2, 6], [38, 6]); c.stroke(); c.setLineDash([5]); linea(c, [2, 14], [38, 14]); c.stroke(); c.setLineDash([1, 2, 7]); linea(c, [2, 22], [38, 22]); c.stroke(); c.lineDashOffset = 4; c.setLineDash([6, 3]); linea(c, [2, 30], [38, 30]); c.stroke(); });
escena('guiones-en-curva', { media: 1.2, max: 170, fina: [0.15, 16], nota: 'Skia mide la curva sobre pocas rectas y sus guiones se adelantan' }, (c) => { c.lineWidth = 4; c.setLineDash([5, 3.5]); disco(c, 20, 20, 14); c.stroke(); });
escena('guiones-redondos', { max: 60 }, (c) => { c.lineWidth = 4; c.lineCap = 'round'; c.setLineDash([4, 7]); c.beginPath(); c.moveTo(5, 34); c.bezierCurveTo(5, -10, 35, -10, 35, 34); c.stroke(); });
// En una línea inclinada, Chromium deja derechos los cuadrados de los guiones de longitud cero; SVG 2 §13.5.6 los gira con ella.
escena('guiones-de-longitud-cero', { max: 50 }, (c) => { c.lineWidth = 4; c.setLineDash([0, 6]); c.lineCap = 'round'; linea(c, [5, 7], [36, 12]); c.stroke(); c.lineCap = 'square'; linea(c, [5, 27.4], [36, 27.4]); c.stroke(); });
escena('guiones-en-esquinas', (c) => { c.lineWidth = 4; c.setLineDash([9, 4]); c.lineDashOffset = -3; poligono(c, [[6, 6], [34, 6], [34, 34], [6, 34]]); c.stroke(); });
escena('guion-que-cierra', (c) => { c.lineWidth = 5; c.setLineDash([20, 6]); c.lineDashOffset = 8; poligono(c, [[8, 8], [32, 8], [32, 32], [8, 32]]); c.stroke(); });
escena('guiones-con-escala', (c) => { c.scale(4, 1.5); c.lineWidth = 2; c.setLineDash([1.5, 1]); linea(c, [1, 3], [9, 23]); c.stroke(); });
escena('guiones-diminutos', { media: 2, max: 60, fina: [1, 40], nota: 'guiones menores que un píxel' }, (c) => { c.lineWidth = 5; c.setLineDash([0.7, 0.7]); linea(c, [3.2, 10], [37, 10]); c.stroke(); c.setLineDash([0.2, 0.3]); linea(c, [3, 28.3], [37, 24]); c.stroke(); });

// ---------------------------------------------------------------------------------------------- degradados
abrir('degradado', { media: 0.1, max: 2 });
const llenar = (c, g) => { c.fillStyle = g; c.fillRect(0, 0, 40, 40); };
const paradas = (g, ...p) => { p.forEach(([t, color]) => g.addColorStop(t, color)); return g; };
escena('lineal', (c) => llenar(c, paradas(c.createLinearGradient(0, 0, 40, 0), [0, '#000'], [1, '#fff'])));
escena('lineal-inclinado', (c) => llenar(c, paradas(c.createLinearGradient(5, 8, 33, 31), [0, '#f00'], [0.5, '#0f0'], [1, '#00f'])));
escena('lineal-suave', (c) => llenar(c, paradas(c.createLinearGradient(0, 0, 40, 40), [0, '#404448'], [1, '#484a4e'])));
escena('lineal-con-corte', (c) => llenar(c, paradas(c.createLinearGradient(0, 0, 37, 11), [0, '#fd0'], [0.33, '#fd0'], [0.33, '#07c'], [0.66, '#07c'], [0.66, '#a00'], [1, '#a00'])));
escena('lineal-alfa', { max: 3 }, (c) => llenar(c, paradas(c.createLinearGradient(0, 0, 40, 6), [0, 'rgba(255,0,0,1)'], [1, 'rgba(0,0,255,0)'])));
escena('lineal-alfa-sobre-color', { media: 0.26, nota: 'dos redondeos de medio nivel, el del tramado y el de la mezcla' }, (c) => { c.fillStyle = '#fc3'; c.fillRect(0, 0, 40, 40); llenar(c, paradas(c.createLinearGradient(0, 0, 0, 40), [0, 'rgba(0,80,160,0.9)'], [0.6, 'rgba(255,255,255,0.1)'], [1, 'rgba(0,0,0,0.5)'])); });
escena('muchas-paradas', (c) => { const g = c.createLinearGradient(1, 1, 39, 7); for (let i = 0; i <= 12; i++) g.addColorStop(i / 12, `rgba(${(i * 91) % 256},${(i * 53) % 256},${(i * 197) % 256},1)`); llenar(c, g); });
escena('paradas-que-no-llegan', (c) => llenar(c, paradas(c.createLinearGradient(4, 0, 36, 0), [0.3, '#204060'], [0.7, '#e0a040'])));
escena('una-parada', { max: 0, media: 0 }, (c) => llenar(c, paradas(c.createLinearGradient(4, 0, 36, 0), [0.5, '#204060'])));
escena('sin-paradas', { max: 0, media: 0 }, (c) => llenar(c, c.createLinearGradient(4, 0, 36, 0)));
escena('lineal-transformado', { media: 0.22, max: 25 }, (c) => { c.fillStyle = paradas(c.createLinearGradient(0, 0, 10, 0), [0, '#000'], [0.5, '#f80'], [1, '#fff']); c.translate(20, 20); c.rotate(0.7); c.scale(2, 1); c.fillRect(-7, -14, 14, 28); });
escena('lineal-lejos', (c) => { c.translate(-1e5, -5e4); c.fillStyle = paradas(c.createLinearGradient(1e5, 5e4, 1e5 + 40, 5e4 + 40), [0, '#036'], [1, '#fc0']); c.fillRect(1e5, 5e4, 40, 40); });
escena('radial', (c) => llenar(c, paradas(c.createRadialGradient(20, 20, 0, 20, 20, 20), [0, '#fff'], [1, '#024'])));
escena('radial-hueco', (c) => llenar(c, paradas(c.createRadialGradient(20, 20, 8, 20, 20, 18), [0, '#f40'], [0.5, '#ff8'], [1, '#04f'])));
escena('radial-hacia-dentro', (c) => llenar(c, paradas(c.createRadialGradient(20, 20, 18, 20, 20, 5), [0, '#f40'], [1, '#04f'])));
escena('radial-con-foco', (c) => llenar(c, paradas(c.createRadialGradient(13, 14, 2, 20, 20, 19), [0, '#fff'], [0.7, '#c22'], [1, '#200'])));
escena('radial-cono', { max: 12, nota: 'el borde del cono no se suaviza: un píxel puede caer a un lado o a otro' }, (c) => llenar(c, paradas(c.createRadialGradient(8, 20, 3, 28, 20, 9), [0, '#0a0'], [0.5, '#ff0'], [1, '#a00'])));
escena('radial-cono-invertido', { max: 12 }, (c) => llenar(c, paradas(c.createRadialGradient(30, 12, 8, 14, 26, 2), [0, '#0af'], [1, '#408'])));
escena('radial-cilindro', { max: 12 }, (c) => llenar(c, paradas(c.createRadialGradient(10, 14, 7, 28, 24, 7), [0, '#0af'], [1, '#408'])));
escena('radial-tangente', { max: 12, media: 0.4 }, (c) => llenar(c, paradas(c.createRadialGradient(10, 20, 0, 20, 20, 10), [0, '#fff'], [1, '#408'])));
escena('radial-degenerado', { max: 0, media: 0 }, (c) => llenar(c, paradas(c.createRadialGradient(20, 20, 9, 20, 20, 9), [0, '#fff'], [1, '#408'])));
escena('radial-transformado', { media: 0.31, max: 35 }, (c) => { c.transform(1.6, 0.3, -0.4, 0.7, 10, 8); c.fillStyle = paradas(c.createRadialGradient(8, 12, 1, 10, 14, 13), [0, '#ffd'], [1, '#063']); c.fillRect(0, 0, 22, 30); });
escena('conico', { max: 3 }, (c) => llenar(c, paradas(c.createConicGradient(0, 20, 20), [0, '#f00'], [0.33, '#0f0'], [0.66, '#00f'], [1, '#f00'])));
escena('conico-girado', { max: 3 }, (c) => llenar(c, paradas(c.createConicGradient(-1.1, 13.3, 25.2), [0, '#000'], [1, '#fff'])));
escena('conico-tarta', { media: 0.2, max: 175, nota: 'cortes: un píxel puede caer a un lado o a otro' }, (c) => llenar(c, paradas(c.createConicGradient(0.5, 20, 20), [0, '#e44'], [0.25, '#e44'], [0.25, '#4a4'], [0.6, '#4a4'], [0.6, '#46e'], [1, '#46e'])));
escena('en-un-trazo', { media: 0.8, max: 90 }, (c) => { c.strokeStyle = paradas(c.createLinearGradient(4, 0, 36, 0), [0, '#f06'], [1, '#06f']); c.lineWidth = 7; c.lineCap = 'round'; c.beginPath(); c.moveTo(7, 30); c.bezierCurveTo(10, 0, 30, 0, 33, 30); c.stroke(); });
escena('con-alfa-global', (c) => { c.globalAlpha = 0.4; llenar(c, paradas(c.createLinearGradient(0, 0, 40, 0), [0, '#f00'], [1, 'rgba(0,255,0,0.5)'])); });

// ---------------------------------------------------------------------------------------------- motivos e imágenes
abrir('motivo', { media: 0.5, max: 6 });
for (const rep of ['repeat', 'repeat-x', 'repeat-y', 'no-repeat']) escena(rep, { max: 1 }, (c) => { c.translate(6, 5); c.fillStyle = c.createPattern(img('bandera'), rep); c.fillRect(-6, -5, 40, 40); });
escena('ampliado', { media: 2.95, max: 20, nota: 'con la calidad baja, Skia reparte los pesos en dieciseisavos' }, (c) => { const p = c.createPattern(img('bandera'), 'repeat'); p.setTransform(4.5, 0, 0, 3.2, 3, 7); c.fillStyle = p; c.fillRect(0, 0, 40, 40); });
escena('ampliado-sin-suavizar', { max: 1 }, (c) => { c.imageSmoothingEnabled = false; const p = c.createPattern(img('bandera'), 'repeat'); p.setTransform(4.3, 0, 0, 3.2, 3, 7); c.fillStyle = p; c.fillRect(0, 0, 40, 40); });
escena('girado', { media: 1.78, max: 20 }, (c) => { const p = c.createPattern(img('rampa'), 'repeat'); p.setTransform(1.5, 0.8, -0.8, 1.5, 3, 7); c.fillStyle = p; c.fillRect(0, 0, 40, 40); });
escena('repeat-x-ampliado', { max: 12 }, (c) => { const p = c.createPattern(img('rampa'), 'repeat-x'); p.setTransform(1.7, 0, 0, 2.3, 2, 9); c.fillStyle = p; c.fillRect(0, 0, 40, 40); });
escena('con-alfa', { max: 2 }, (c) => { c.fillStyle = '#ffd040'; c.fillRect(0, 0, 40, 40); c.fillStyle = c.createPattern(img('ruido'), 'repeat'); disco(c, 20, 20, 60); c.fill(); });
escena('en-un-trazo', { media: 0.8, max: 40 }, (c) => { c.strokeStyle = c.createPattern(img('rampa'), 'repeat'); c.lineWidth = 9; linea(c, [6, 6], [34, 20], [6, 34]); c.stroke(); });

abrir('imagen', { media: 0.4, max: 6 });
escena('a-su-tamano', { max: 1 }, (c) => { c.fillStyle = '#ccc'; c.fillRect(0, 0, 40, 40); c.drawImage(img('ruido'), 7, 9); });
escena('en-media-posicion', { max: 9 }, (c) => c.drawImage(img('rampa'), 7.5, 9.25));
escena('ampliada', { media: 0.52, max: 9 }, (c) => c.drawImage(img('rampa'), 3, 4, 33, 30));
escena('ampliada-calidad-media', { max: 2 }, (c) => { c.imageSmoothingQuality = 'medium'; c.drawImage(img('rampa'), 3, 4, 33, 30); });
escena('ampliada-sin-suavizar', { max: 1 }, (c) => { c.imageSmoothingEnabled = false; c.drawImage(img('bandera'), 3.4, 4.6, 33.3, 30.7); });
escena('recorte-de-origen', { max: 9 }, (c) => c.drawImage(img('rampa'), 2, 1, 4, 3, 4, 5, 32, 27));
escena('recorte-fraccionario', { media: 0.56, max: 9 }, (c) => c.drawImage(img('rampa'), 1.5, 0.75, 4.25, 3.5, 4.4, 5.7, 31.5, 26.2));
escena('origen-fuera', { max: 9 }, (c) => c.drawImage(img('rampa'), -4, -3, 10, 7, 2, 2, 35, 35));
escena('origen-del-reves', { media: 0.73, max: 9 }, (c) => c.drawImage(img('rampa'), 8, 6, -8, -6, 2, 2, 35, 35));
escena('reflejada', { media: 0.52, max: 9 }, (c) => { c.translate(38, 2); c.scale(-1, 1); c.drawImage(img('rampa'), 0, 0, 33, 30); });
escena('girada', { max: 40, media: 0.8 }, (c) => { c.translate(20, 20); c.rotate(0.5); c.drawImage(img('rampa'), -14, -10, 28, 20); });
escena('alfa-global', { max: 9 }, (c) => { c.globalAlpha = 0.45; c.fillRect(0, 0, 20, 40); c.drawImage(img('rampa'), 3, 4, 33, 30); });
escena('mas-fina-que-un-pixel', { max: 9 }, (c) => { c.drawImage(img('rampa'), 4.3, 2, 0.6, 30); c.drawImage(img('rampa'), 10, 5.2, 25, 0.4); });
escena('reducida-calidad-baja', { media: 1.86, max: 20 }, (c) => c.drawImage(img('detalle'), 3, 3, 30, 30));
escena('reducida-calidad-media', { max: 8 }, (c) => { c.imageSmoothingQuality = 'medium'; c.drawImage(img('detalle'), 3, 3, 30, 30); });
escena('reducida-a-un-tercio', { max: 8 }, (c) => { c.imageSmoothingQuality = 'medium'; c.drawImage(img('detalle'), 3, 3, 16, 16); });
escena('reducida-a-un-septimo', { max: 8 }, (c) => { c.imageSmoothingQuality = 'medium'; c.drawImage(img('detalle'), 3, 3, 7, 7); c.drawImage(img('impar'), 15, 3, 4, 3); });
escena('reducida-desigual', { max: 12 }, (c) => { c.imageSmoothingQuality = 'medium'; c.drawImage(img('detalle'), 3, 3, 36, 12); c.drawImage(img('impar'), 3, 20, 6, 13); });

// ---------------------------------------------------------------------------------------------- mezclas
abrir('mezcla', { media: 0.6, max: 5 });
const MODOS = ['source-over', 'source-in', 'source-out', 'source-atop', 'destination-over', 'destination-in', 'destination-out', 'destination-atop', 'lighter', 'copy', 'xor',
  'multiply', 'screen', 'overlay', 'darken', 'lighten', 'color-dodge', 'color-burn', 'hard-light', 'soft-light', 'difference', 'exclusion', 'hue', 'saturation', 'color', 'luminosity'];
for (const modo of MODOS) escena(modo, (c) => { fondo(c); c.globalCompositeOperation = modo;
  const g = paradas(c.createLinearGradient(4, 0, 38, 0), [0, '#ffcc00'], [0.4, 'rgba(0,120,255,0.7)'], [1, 'rgba(255,0,120,0.35)']);
  c.fillStyle = g; c.fillRect(4, 5, 32, 30); });
for (const modo of ['source-in', 'source-out', 'destination-in', 'destination-atop', 'copy', 'xor', 'lighter', 'multiply']) escena(`${modo}-con-bordes`, { max: 34, media: 1 }, (c) => { fondo(c); c.globalCompositeOperation = modo; c.fillStyle = 'rgba(20,90,220,0.8)'; disco(c, 20, 20, 14.5); c.fill(); });
for (const modo of ['source-in', 'destination-atop', 'copy']) escena(`${modo}-con-recorte`, { max: 50, media: 1 }, (c) => { fondo(c); disco(c, 17, 20, 14); c.clip(); c.globalCompositeOperation = modo; c.fillStyle = 'rgba(20,90,220,0.8)'; c.fillRect(12.5, 8, 30, 20); });
escena('imagen-con-multiply', (c) => { fondo(c); c.globalCompositeOperation = 'multiply'; c.drawImage(img('ruido'), 2, 2, 32, 32); });

// ---------------------------------------------------------------------------------------------- recortes
abrir('recorte', { media: 0.8, max: 36 });
escena('rect', { media: 0, max: 0 }, (c) => { c.beginPath(); c.rect(5, 6, 20, 15); c.clip(); c.fillStyle = '#06a'; c.fillRect(0, 0, 40, 40); });
escena('rect-fraccion', { media: 0.27, max: 30, nota: 'Skia recorta con cuatro niveles por eje' }, (c) => { c.beginPath(); c.rect(5.4, 6.3, 20.5, 15.1); c.clip(); c.fillStyle = '#06a'; c.fillRect(0, 0, 40, 40); });
escena('disco', { max: 50 }, (c) => { disco(c, 20, 20, 16.4); c.clip(); c.fillStyle = '#06a'; c.fillRect(0, 0, 40, 40); });
escena('evenodd', (c) => { estrella(c, 20, 21, 19); c.clip('evenodd'); c.fillRect(0, 0, 40, 40); });
escena('anidado', { max: 50 }, (c) => { disco(c, 15, 20, 14); c.clip(); disco(c, 26, 20, 14); c.clip(); c.fillStyle = '#a60'; c.fillRect(0, 0, 40, 40); });
escena('anidado-y-restaurado', (c) => { disco(c, 20, 20, 18); c.clip(); c.save(); c.beginPath(); c.rect(10.5, 0, 10, 40); c.clip(); c.fillStyle = '#f00'; c.fillRect(0, 0, 40, 40); c.restore(); c.fillStyle = 'rgba(0,0,255,0.4)'; c.fillRect(0, 15, 40, 10); });
escena('figura-sobre-figura', { max: 40 }, (c) => { disco(c, 20, 20, 15); c.clip(); c.fillStyle = '#0a5'; estrella(c, 20, 20, 19); c.fill(); });
escena('vacio', { media: 0, max: 0 }, (c) => { c.beginPath(); c.clip(); c.fillRect(0, 0, 40, 40); });
escena('con-degradado', { max: 40 }, (c) => { c.beginPath(); c.roundRect(4, 4, 32, 32, 12); c.clip(); llenar(c, paradas(c.createLinearGradient(0, 0, 40, 40), [0, '#f80'], [1, '#08f'])); });
escena('con-trazo-y-letra', { media: 0.88, max: 70 }, (c) => { letra(c, 8, 28, 48); c.clip(); c.lineWidth = 5; for (let i = 0; i < 6; i++) { c.strokeStyle = i % 2 ? '#c00' : '#00c'; linea(c, [0, i * 8], [40, i * 8 + 6]); c.stroke(); } });
escena('con-imagen', (c) => { disco(c, 20, 20, 13); c.clip(); c.drawImage(img('rampa'), 0, 0, 40, 40); });
escena('girado', (c) => { c.save(); c.translate(20, 20); c.rotate(0.4); c.beginPath(); c.rect(-12, -12, 24, 24); c.clip(); c.restore(); c.fillRect(0, 0, 40, 40); });
escena('clear-rect', { max: 80 }, (c) => { c.fillStyle = '#639'; c.fillRect(0, 0, 40, 40); c.clearRect(5, 5, 10, 10); c.clearRect(20.5, 5.25, 10.5, 9.5); disco(c, 20, 28, 9); c.clip(); c.clearRect(0, 0, 40, 40); });

// ---------------------------------------------------------------------------------------------- sombras
abrir('sombra', { media: 0.8, max: 8 });
const sombra = (c, x, y, b, color = 'rgba(0,0,0,0.8)') => { c.shadowOffsetX = x; c.shadowOffsetY = y; c.shadowBlur = b; c.shadowColor = color; };
escena('dura', { max: 1 }, (c) => { sombra(c, 6, 5, 0, '#888'); c.fillStyle = '#c33'; c.fillRect(6, 6, 20, 20); });
escena('rect', (c) => { sombra(c, 4, 4, 8); c.fillStyle = '#c33'; c.fillRect(8, 8, 18, 18); });
escena('rect-grande', { w: 60, h: 60 }, (c) => { sombra(c, 0, 0, 24, '#000'); c.fillStyle = '#fff'; c.fillRect(20, 20, 20, 20); });
escena('poca', (c) => { sombra(c, 2, 3, 2, '#000'); c.fillStyle = '#3c3'; c.fillRect(8, 8, 18, 18); });
escena('disco', { max: 30, media: 1.2 }, (c) => { sombra(c, 5, 6, 7, '#036'); c.fillStyle = '#fc0'; disco(c, 17, 16, 11); c.fill(); });
escena('trazo', { max: 40, media: 1.5 }, (c) => { sombra(c, 3, 5, 5, '#a00'); c.lineWidth = 4; linea(c, [6, 8], [30, 14], [10, 26]); c.stroke(); });
escena('letra', { media: 1.5, max: 60 }, (c) => { sombra(c, 2, 2, 4, '#06f'); letra(c, 6, 26, 44); c.fill(); });
escena('imagen', { max: 15 }, (c) => { sombra(c, 4, 4, 6, '#000'); c.drawImage(img('bandera'), 5, 5, 24, 24); });
escena('de-algo-translucido', (c) => { sombra(c, 5, 5, 6, '#000'); c.fillStyle = 'rgba(255,0,0,0.5)'; c.fillRect(6, 6, 20, 20); });
escena('no-la-transforma', { max: 30 }, (c) => { c.translate(20, 6); c.rotate(0.6); c.scale(1.5, 1); sombra(c, 6, 0, 4, '#000'); c.fillStyle = '#39c'; c.fillRect(0, 0, 11, 14); });
escena('con-alfa-global', (c) => { c.globalAlpha = 0.5; sombra(c, 4, 4, 6, '#000'); c.fillStyle = '#c0f'; c.fillRect(6, 6, 20, 20); });
escena('con-multiply', (c) => { fondo(c); c.globalCompositeOperation = 'multiply'; sombra(c, 4, 4, 6, '#444'); c.fillStyle = '#fc6'; c.fillRect(6, 6, 20, 20); });
escena('con-destination-over', (c) => { fondo(c); c.globalCompositeOperation = 'destination-over'; sombra(c, 5, 4, 6, '#00f'); c.fillStyle = '#fc6'; c.fillRect(10, 6, 20, 20); });
escena('desplazamiento-fraccionario', { max: 35, nota: 'la sombra de un rectángulo, Skia la coloca en píxeles enteros' }, (c) => { sombra(c, 3.5, 4.25, 4, '#000'); c.fillStyle = '#fc6'; c.fillRect(6, 6, 20, 20); });
escena('desplazamiento-fraccionario-de-un-trazado', { max: 6 }, (c) => { sombra(c, 3.5, 4.25, 4, '#000'); c.fillStyle = '#fc6'; poligono(c, [[6, 6], [26, 6], [26, 26], [16, 26.01], [6, 26]]); c.fill(); });

// ---------------------------------------------------------------------------------------------- filtros
abrir('filtro', { media: 0.5, max: 4 });
const muestra = (c) => { c.fillStyle = paradas(c.createLinearGradient(6, 0, 34, 0), [0, '#f00'], [0.35, '#fc0'], [0.65, '#0a8'], [1, '#33f']); c.fillRect(6, 6, 28, 14); c.fillStyle = 'rgba(120,60,200,0.6)'; c.fillRect(6, 20, 28, 13); };
for (const f of ['brightness(1.5)', 'brightness(0.4)', 'contrast(0.5)', 'contrast(2)', 'grayscale(1)', 'grayscale(0.4)', 'sepia(1)', 'sepia(0.5)', 'saturate(0.3)', 'saturate(3)', 'hue-rotate(90deg)',
  'hue-rotate(200deg)', 'invert(1)', 'invert(0.3)', 'opacity(0.4)']) escena(f, (c) => { c.filter = f; muestra(c); });
escena('cadena', (c) => { c.filter = 'sepia(0.7) brightness(1.4) contrast(1.3) hue-rotate(40deg)'; muestra(c); });
for (const s of [0.5, 1, 1.7, 2, 3, 5, 9]) escena(`blur(${s}px)`, { max: 3 }, (c) => { c.filter = `blur(${s}px)`; c.fillStyle = '#c30'; c.fillRect(12, 13, 17, 14); });
escena('blur-de-un-degradado', { max: 4 }, (c) => { c.filter = 'blur(3px)'; muestra(c); });
escena('blur-y-recorte', { max: 4 }, (c) => { c.beginPath(); c.rect(5, 5, 20, 30); c.clip(); c.filter = 'blur(4px)'; c.fillRect(10, 10, 28, 20); });
escena('drop-shadow', { max: 6 }, (c) => { c.filter = 'drop-shadow(4px 5px 3px rgba(0,0,120,0.7))'; c.fillStyle = '#e92'; c.fillRect(8, 7, 18, 18); });
escena('drop-shadow-de-un-hueco', { media: 1.28, max: 85 }, (c) => { c.filter = 'drop-shadow(3px 3px 2px #000)'; c.strokeStyle = '#e92'; c.lineWidth = 4; disco(c, 18, 18, 11); c.stroke(); });
escena('blur-con-escala', { max: 4, nota: 'el filtro no se escala con el lienzo' }, (c) => { c.scale(3, 3); c.filter = 'blur(2px)'; c.fillRect(4, 4, 6, 6); });

// ---------------------------------------------------------------------------------------------- sombras de caja
// `caja([x, y, ancho, alto], radios, box-shadow)` no es de canvas: la página la dibuja con un <div>.
abrir('caja', { media: 0.3, max: 3, fina: [0.3, 3] });
const recta = [[0, 0], [0, 0], [0, 0], [0, 0]], redonda = (rx, ry = rx) => [[rx, ry], [rx, ry], [rx, ry], [rx, ry]];
escena('recta', { max: 5 }, (c) => c.caja([12, 11, 16, 14], recta, '0px 0px 8px 0px rgba(0,0,0,1)'));
escena('redonda', { max: 25, fina: [0.3, 5] }, (c) => c.caja([10, 10, 20, 18], redonda(6), '2px 3px 8px 0px rgba(0,0,0,1)'));
escena('apenas-desenfocada', { max: 35, fina: [0.3, 7] }, (c) => c.caja([10, 10, 20, 18], redonda(6), '3px 4px 2px 0px rgba(0,0,0,1)'));
escena('nitida', { max: 40, fina: [0.3, 5] }, (c) => c.caja([10, 10, 20, 18], redonda(6), '5px 5px 0px 0px rgba(200,0,80,1)'));
// Sin versión fina: ampliada 16 veces, su desenfoque pasaría del máximo de Skia.
escena('muy-desenfocada', { w: 60, h: 60, max: 10, fina: false }, (c) => c.caja([24, 24, 12, 12], redonda(3), '0px 4px 30px 6px rgba(0,0,0,1)'));
escena('elipses-distintas', { max: 30, fina: [0.3, 5] }, (c) => c.caja([9, 9, 22, 22], [[3, 9], [11, 4], [6, 6], [0, 0]], '3px 2px 6px 0px rgba(0,0,0,1)'));
escena('extendida', { media: 0.44, max: 40, fina: [0.3, 6] }, (c) => c.caja([14, 14, 12, 12], redonda(4), '0px 0px 5px 5px rgba(0,0,0,1)'));
escena('extendida-nitida', { media: 0.36, max: 70 }, (c) => c.caja([14, 14, 12, 12], redonda(3), '0px 0px 0px 8px rgba(0,0,0,1)'));
escena('encogida', { max: 20, fina: [0.3, 6] }, (c) => c.caja([8, 6, 24, 20], redonda(7), '0px 8px 5px -4px rgba(0,0,0,1)'));
escena('encogida-del-todo', (c) => c.caja([8, 6, 24, 20], redonda(7), '0px 18px 5px -11px rgba(0,0,0,1)'));
escena('interior', { media: 0.46, max: 25, fina: [0.36, 6] }, (c) => c.caja([5, 5, 30, 30], redonda(8), 'inset 0px 0px 8px 0px rgba(0,0,0,1)'));
escena('interior-movida', { media: 0.89, max: 40, fina: [0.43, 6] }, (c) => c.caja([5, 5, 30, 30], redonda(12, 6), 'inset 5px 4px 6px 0px rgba(0,60,200,1)'));
escena('interior-estrecha', { media: 0.68, max: 80, fina: [0.3, 5] }, (c) => c.caja([5, 5, 30, 30], redonda(9), 'inset 0px 0px 4px 6px rgba(0,0,0,1)'));
escena('interior-ensanchada', { max: 45, fina: [0.3, 5] }, (c) => c.caja([5, 5, 30, 30], redonda(4), 'inset 9px 9px 4px -5px rgba(0,0,0,1)'));
escena('interior-muy-ensanchada', { max: 25 }, (c) => c.caja([14, 14, 12, 12], redonda(3), 'inset 13px 13px 0px -8px rgba(0,0,0,1)'));
escena('interior-que-lo-tapa-todo', { max: 45 }, (c) => c.caja([5, 5, 30, 30], redonda(4), 'inset 0px 0px 4px 20px rgba(0,0,0,1)'));
escena('pildora', { w: 60, h: 30, max: 20, fina: [0.3, 5] }, (c) => c.caja([10, 10, 40, 10], redonda(99), '0px 0px 6px 1px rgba(0,0,0,1)'));
escena('circulo', { media: 0.76, max: 30 }, (c) => c.caja([10, 10, 20, 20], redonda(10), '0px 0px 10px 0px rgba(0,0,0,1)'));

// ---------------------------------------------------------------------------------------------- píxeles
abrir('pixeles', { media: 0, max: 0 });
const datos = (nombre) => ({ datos: nombre });
escena('put-image-data', { max: 1, media: 0.05 }, (c) => { c.fillStyle = '#0f0'; c.fillRect(0, 0, 40, 40); c.putImageData(datos('ruido'), 5, 7); });
escena('put-image-data-fuera', { max: 1, media: 0.05 }, (c) => { c.putImageData(datos('ruido'), -5, -7); c.putImageData(datos('ruido'), 33, 30); c.putImageData(datos('ruido'), 100, 0); });
escena('put-image-data-sucio', { max: 1, media: 0.05 }, (c) => { c.putImageData(datos('ruido'), 5, 5, 3, 4, 8, 6); c.putImageData(datos('ruido'), 20, 20, 14, 14, -6, -5); });
escena('put-image-data-no-se-transforma', { max: 1, media: 0.05 }, (c) => { c.translate(50, 50); c.globalAlpha = 0.1; c.beginPath(); c.rect(0, 0, 1, 1); c.clip(); c.putImageData(datos('ruido'), 5, 5); });
