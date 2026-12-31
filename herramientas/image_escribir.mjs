// Escritores de imágenes para fabricar archivos que las herramientas normales no producen: todas las variantes de PNG, GIF, BMP, ICO y JPEG,
// también las raras y las incorrectas. No comparten nada con los decodificadores de Faro.
import { crc32, deflateSync } from 'node:zlib';

export const u16 = (v) => [v & 255, (v >> 8) & 255];
export const u32 = (v) => [...u16(v & 65535), ...u16((v >>> 16) & 65535)];
export const b16 = (v) => [(v >> 8) & 255, v & 255];
export const b32 = (v) => [...b16((v >>> 16) & 65535), ...b16(v & 65535)];

// ------------------------------------------------------------------ PNG
export function trozo(tipo, datos, crc) {
  const c = Buffer.concat([Buffer.from(tipo, 'latin1'), Buffer.from(datos)]);
  return Buffer.concat([Buffer.from(b32(datos.length)), c, Buffer.from(b32(crc ?? crc32(c)))]);
}
const FIRMA = Buffer.from([0x89, 0x50, 0x4e, 0x47, 13, 10, 26, 10]);
const CANALES = { 0: 1, 2: 3, 3: 1, 4: 2, 6: 4 };
const ADAM7 = [[0, 0, 8, 8], [4, 0, 8, 8], [0, 4, 4, 8], [2, 0, 4, 4], [0, 2, 2, 4], [1, 0, 2, 2], [0, 1, 1, 2]];
const paeth = (a, b, c) => { const p = a + b - c, x = Math.abs(p - a), y = Math.abs(p - b), z = Math.abs(p - c); return x <= y && x <= z ? a : y <= z ? b : c; };

/** Filas filtradas, sin comprimir. `muestra(x, y, canal)` da valores enteros de `bits` bits; `filtro(y)`, el filtro de cada fila. */
export function filasPng({ ancho, alto, color, bits, entrelazado, muestra, filtro }) {
  const n = CANALES[color], salida = [], bpp = Math.max(1, (n * bits) >> 3);
  const pasada = (w, h, fx, fy) => {
    if (!w || !h) return;
    let antes = new Uint8Array(Math.ceil((w * n * bits) / 8));
    for (let y = 0; y < h; y++) {
      const f = new Uint8Array(antes.length);
      for (let x = 0; x < w; x++) for (let c = 0; c < n; c++) {
        const v = muestra(fx(x), fy(y), c), i = x * n + c;
        if (bits === 16) { f[i * 2] = v >> 8; f[i * 2 + 1] = v & 255; } else if (bits === 8) f[i] = v; else f[(i * bits) >> 3] |= v << (8 - bits - ((i * bits) & 7));
      }
      const t = filtro(y), g = f.map((v, i) => { const a = i >= bpp ? f[i - bpp] : 0, b = antes[i], c = i >= bpp ? antes[i - bpp] : 0;
        return v - [0, a, b, (a + b) >> 1, paeth(a, b, c)][t > 4 ? 0 : t]; });
      salida.push(t, ...g); antes = f;
    }
  };
  if (!entrelazado) pasada(ancho, alto, (x) => x, (y) => y);
  else for (const [x0, y0, dx, dy] of ADAM7) pasada(Math.ceil((ancho - x0) / dx), Math.ceil((alto - y0) / dy), (x) => x0 + x * dx, (y) => y0 + y * dy);
  return Buffer.from(salida);
}
export const cabeceraPng = (o) => trozo('IHDR', [...b32(o.ancho), ...b32(o.alto), o.bits, o.color, 0, 0, o.entrelazado ? 1 : 0]);
/** Un PNG entero. `antes` son trozos entre la cabecera y los píxeles; `corte`, el tamaño de cada IDAT. */
export function png(o) {
  const z = o.comprimido ?? deflateSync(filasPng(o)), partes = [], corte = o.corte ?? z.length;
  for (let i = 0; i < z.length; i += corte) partes.push(trozo('IDAT', z.subarray(i, i + corte)));
  return Buffer.concat([FIRMA, cabeceraPng(o), ...(o.antes ?? []), ...partes, ...(o.despues ?? []), trozo('IEND', [])]);
}
/** APNG de RGBA. Cada fotograma: { x, y, ancho, alto, num, den, retirar, mezclar, muestra }. Con `oculta`, la imagen normal no sale en la animación. */
export function apng({ ancho, alto, fotogramas, vueltas = 0, oculta, antes = [] }) {
  let orden = 0; const base = { color: 6, bits: 8, filtro: (y) => y % 5 };
  const partes = [FIRMA, cabeceraPng({ ...base, ancho, alto }), trozo('acTL', [...b32(fotogramas.length), ...b32(vueltas)]), ...antes];
  if (oculta) partes.push(trozo('IDAT', deflateSync(filasPng({ ...base, ancho, alto, muestra: oculta }))));
  fotogramas.forEach((f, i) => {
    partes.push(trozo('fcTL', [...b32(orden++), ...b32(f.ancho), ...b32(f.alto), ...b32(f.x), ...b32(f.y), ...b16(f.num ?? 1), ...b16(f.den ?? 10), f.retirar ?? 0, f.mezclar ?? 0]));
    const z = deflateSync(filasPng({ ...base, ancho: f.ancho, alto: f.alto, muestra: f.muestra }));
    if (i === 0 && !oculta) partes.push(trozo('IDAT', z));
    else { const m = z.length >> 1; for (const t of [z.subarray(0, m), z.subarray(m)]) partes.push(trozo('fdAT', [...b32(orden++), ...t])); }
  });
  partes.push(trozo('IEND', []));
  return Buffer.concat(partes);
}

// ------------------------------------------------------------------ GIF
export function lzw(indices, minimo) {
  const salida = []; let bits = 0, n = 0;
  const poner = (c, w) => { bits |= c << n; n += w; while (n >= 8) { salida.push(bits & 255); bits >>>= 8; n -= 8; } };
  const borrar = 1 << minimo; let ancho = minimo + 1, tabla = new Map(), siguiente = borrar + 2, previo = -1;
  poner(borrar, ancho);
  for (const i of indices) {
    if (previo < 0) { previo = i; continue; }
    const clave = (previo << 8) | i, c = tabla.get(clave);
    if (c !== undefined) { previo = c; continue; }
    poner(previo, ancho); previo = i;
    if (siguiente < 4096) { tabla.set(clave, siguiente); if (siguiente === 1 << ancho && ancho < 12) ancho++; siguiente++; }
    else { poner(borrar, ancho); tabla = new Map(); siguiente = borrar + 2; ancho = minimo + 1; }
  }
  if (previo >= 0) poner(previo, ancho);
  if (siguiente === 1 << ancho && ancho < 12) ancho++;
  poner(borrar + 1, ancho); if (n > 0) salida.push(bits & 255);
  return salida;
}
export const subbloques = (d) => { const s = []; for (let i = 0; i < d.length; i += 255) { const t = d.slice(i, i + 255); s.push(t.length, ...t); } s.push(0); return s; };
const paletaGif = (p) => { const k = Math.max(1, Math.ceil(Math.log2(p.length))); const c = p.flat(); while (c.length < 3 << k) c.push(0); return [k - 1, c]; };
/** Cada fotograma: { x, y, ancho, alto, indice(x, y), paleta, entrelazado, retardo, retirar, transparente, control, crudo }. */
export function gif({ ancho, alto, paleta, vueltas, fotogramas, fondo = 0, comentario, cola = [0x3b] }) {
  const s = [...Buffer.from('GIF89a'), ...u16(ancho), ...u16(alto)];
  if (paleta) { const [k, c] = paletaGif(paleta); s.push(0xf0 | k, fondo, 0, ...c); } else s.push(0x70, fondo, 0);
  if (vueltas !== undefined) s.push(0x21, 0xff, 11, ...Buffer.from('NETSCAPE2.0'), 3, 1, ...u16(vueltas), 0);
  if (comentario) s.push(0x21, 0xfe, ...subbloques([...Buffer.from(comentario)]));
  for (const f of fotogramas) {
    if (f.control !== false) s.push(0x21, 0xf9, 4, ((f.retirar ?? 0) << 2) | (f.transparente !== undefined ? 1 : 0), ...u16(f.retardo ?? 10), f.transparente ?? 0, 0);
    s.push(0x2c, ...u16(f.x ?? 0), ...u16(f.y ?? 0), ...u16(f.ancho), ...u16(f.alto));
    const marcas = f.entrelazado ? 0x40 : 0;
    if (f.paleta) { const [k, c] = paletaGif(f.paleta); s.push(marcas | 0x80 | k, ...c); } else s.push(marcas);
    const filas = [...Array(f.alto).keys()], orden = f.entrelazado ? [[0, 8], [4, 8], [2, 4], [1, 2]].flatMap(([a, d]) => filas.filter((y) => y % d === a)) : filas;
    const minimo = f.minimo ?? Math.max(2, Math.ceil(Math.log2((f.paleta ?? paleta ?? [0, 0]).length)));
    s.push(minimo, ...subbloques(f.crudo ?? lzw(orden.flatMap((y) => Array.from({ length: f.ancho }, (_, x) => f.indice(x, y))), minimo)));
  }
  return Buffer.from([...s, ...cola]);
}

// ------------------------------------------------------------------ BMP e ICO
/** `pixel(x, y)` da el valor guardado. `cabecera` es su tamaño: 12, 16, 40, 52, 56, 64, 108 o 124. */
export function bmp({ ancho, alto, bits, cabecera = 40, compresion = 0, mascaras, paleta = [], pixel, arribaAbajo, datos, icono, usados, desplazamiento }) {
  const paso = Math.ceil((ancho * bits) / 32) * 4, cuerpo = datos ? [...datos] : [];
  if (!datos) for (let i = 0; i < alto; i++) {
    const y = arribaAbajo ? i : alto - 1 - i, f = new Uint8Array(paso);
    for (let x = 0; x < ancho; x++) { const v = pixel(x, y);
      if (bits >= 8) for (let k = 0; k < bits / 8; k++) f[(x * bits) / 8 + k] = Math.floor(v / 2 ** (8 * k)) & 255; else f[(x * bits) >> 3] |= v << (8 - bits - ((x * bits) & 7)); }
    cuerpo.push(...f);
  }
  let c;
  if (cabecera === 12) c = [...u32(12), ...u16(ancho), ...u16(alto), ...u16(1), ...u16(bits)];
  else {
    c = [...u32(cabecera), ...u32(ancho), ...u32(icono ? alto * 2 : arribaAbajo ? -alto : alto), ...u16(1), ...u16(bits), ...u32(compresion), ...u32(cuerpo.length), ...u32(2835), ...u32(2835), ...u32(usados ?? (bits <= 8 ? paleta.length : 0)), ...u32(0)];
    c = c.slice(0, cabecera); if (mascaras) c.push(...mascaras.flatMap(u32));
    while (c.length < cabecera) c.push(0);
    if (cabecera >= 108) c.splice(56, 4, ...Buffer.from('BGRs'));
  }
  for (const [r, g, b] of paleta) c.push(b, g, r, ...(cabecera === 12 ? [] : [0]));
  if (icono) return Buffer.from([...c, ...cuerpo, ...icono]);
  const inicio = 14 + c.length;
  return Buffer.from([0x42, 0x4d, ...u32(inicio + cuerpo.length), 0, 0, 0, 0, ...u32(desplazamiento ?? inicio), ...c, ...cuerpo]);
}
/** La máscara de un icono: `tapa(x, y)` dice qué es transparente. */
export function mascara(ancho, alto, tapa) {
  const paso = Math.ceil(ancho / 32) * 4, s = [];
  for (let y = alto - 1; y >= 0; y--) { const f = new Uint8Array(paso); for (let x = 0; x < ancho; x++) if (tapa(x, y)) f[x >> 3] |= 128 >> (x & 7); s.push(...f); }
  return s;
}
/** Imágenes: { ancho, alto, bits, datos }. En un cursor, `punto`. */
export function ico(imagenes, tipo = 1) {
  let p = 6 + 16 * imagenes.length; const s = [0, 0, ...u16(tipo), ...u16(imagenes.length)];
  for (const i of imagenes) { s.push(i.ancho & 255, i.alto & 255, 0, 0, ...(i.punto ? [...u16(i.punto[0]), ...u16(i.punto[1])] : [...u16(1), ...u16(i.bits)]), ...u32(i.datos.length), ...u32(p)); p += i.datos.length; }
  return Buffer.concat([Buffer.from(s), ...imagenes.map((i) => i.datos)]);
}

// ------------------------------------------------------------------ JPEG secuencial con las tablas de Huffman de la norma
const ZIGZAG = [0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63];
// Códigos planos: todos los símbolos con ocho o nueve bits. Más grandes que los de la norma, pero caben los 256 y se generan solos.
const DC = { cuentas: [0, 0, 0, 12, ...Array(12).fill(0)], valores: [...Array(12).keys()] };
const AC = { cuentas: [0, 0, 0, 0, 0, 0, 0, 100, 162 - 100, 0, 0, 0, 0, 0, 0, 0], valores: [0, 0xf0, ...Array.from({ length: 160 }, (_, i) => (Math.floor(i / 10) << 4) | (i % 10 + 1))] };
const codigos = ({ cuentas, valores }) => { const m = {}; let c = 0, k = 0; cuentas.forEach((n, l) => { for (let i = 0; i < n; i++) m[valores[k++]] = [c++, l + 1]; c <<= 1; }); return m; };
const dct = (b) => { const s = []; for (let v = 0; v < 8; v++) for (let u = 0; u < 8; u++) { let t = 0; for (let y = 0; y < 8; y++) for (let x = 0; x < 8; x++) t += b[y * 8 + x] * Math.cos(((2 * x + 1) * u * Math.PI) / 16) * Math.cos(((2 * y + 1) * v * Math.PI) / 16); s.push((t / 4) * (u ? 1 : Math.SQRT1_2) * (v ? 1 : Math.SQRT1_2)); } return s; };
/**
 * `componentes`: { id, h, v, muestra(x, y) } con las coordenadas en su propio plano. `antes` son marcadores enteros; `barridos`, qué componentes van en
 * cada uno; `reinicio`, cada cuántas unidades.
 */
export function jpeg({ ancho, alto, componentes, antes = [], barridos, reinicio = 0, paso = 8, tabla16 }) {
  const seg = (m, d) => [0xff, m, ...b16(d.length + 2), ...d], s = [0xff, 0xd8, ...antes.flat()];
  const q = Array.from({ length: 64 }, (_, i) => paso + (i >> 2));
  s.push(...seg(0xdb, tabla16 ? [0x10, ...q.flatMap(b16)] : [0, ...q]));
  s.push(...seg(0xc0, [8, ...b16(alto), ...b16(ancho), componentes.length, ...componentes.flatMap((c) => [c.id, (c.h << 4) | c.v, 0])]));
  s.push(...seg(0xc4, [0, ...DC.cuentas, ...DC.valores, 0x10, ...AC.cuentas, ...AC.valores]));
  if (reinicio) s.push(...seg(0xdd, b16(reinicio)));
  const H = Math.max(...componentes.map((c) => c.h)), V = Math.max(...componentes.map((c) => c.v)), dc = codigos(DC), ac = codigos(AC);
  for (const barrido of barridos ?? [componentes.map((_, i) => i)]) {
    s.push(...seg(0xda, [barrido.length, ...barrido.flatMap((i) => [componentes[i].id, 0]), 0, 63, 0]));
    let bits = 0, n = 0; const previo = {};
    const poner = (v, k) => { for (let i = k - 1; i >= 0; i--) { bits = (bits << 1) | ((v >> i) & 1); if (++n === 8) { s.push(bits); if (bits === 255) s.push(0); bits = n = 0; } } };
    const valor = (v) => { const t = v ? 32 - Math.clz32(Math.abs(v)) : 0; return [t, v < 0 ? v + (1 << t) - 1 : v]; };
    const bloque = (i, bx, by) => {
      const c = componentes[i], w = Math.ceil((ancho * c.h) / H), h = Math.ceil((alto * c.v) / V), b = [];
      for (let y = 0; y < 8; y++) for (let x = 0; x < 8; x++) b.push(c.muestra(Math.min(bx * 8 + x, w - 1), Math.min(by * 8 + y, h - 1)) - 128);
      const f = dct(b), z = ZIGZAG.map((k, j) => Math.round(f[k] / q[j]));
      const [t, v] = valor(z[0] - (previo[i] ?? 0)); previo[i] = z[0]; poner(...dc[t]); poner(v, t);
      let ceros = 0;
      for (let k = 1; k < 64; k++) { if (!z[k]) { ceros++; continue; } while (ceros > 15) { poner(...ac[0xf0]); ceros -= 16; } const [a, e] = valor(z[k]); poner(...ac[(ceros << 4) | a]); poner(e, a); ceros = 0; }
      if (ceros) poner(...ac[0]);
    };
    const uno = barrido.length === 1, c0 = componentes[barrido[0]];
    const ux = uno ? Math.ceil(Math.ceil((ancho * c0.h) / H) / 8) : Math.ceil(ancho / (8 * H)), uy = uno ? Math.ceil(Math.ceil((alto * c0.v) / V) / 8) : Math.ceil(alto / (8 * V));
    for (let k = 0; k < ux * uy; k++) {
      if (reinicio && k && k % reinicio === 0) { if (n) poner(127, 8 - n); s.push(0xff, 0xd0 + ((k / reinicio - 1) & 7)); for (const i of barrido) previo[i] = 0; }
      const x = k % ux, y = Math.floor(k / ux);
      if (uno) bloque(barrido[0], x, y); else for (const i of barrido) for (let v = 0; v < componentes[i].v; v++) for (let h = 0; h < componentes[i].h; h++) bloque(i, x * componentes[i].h + h, y * componentes[i].v + v);
    }
    if (n) poner(127, 8 - n);
  }
  s.push(0xff, 0xd9);
  return Buffer.from(s);
}
export const marcador = (m, d) => [0xff, m, ...b16(d.length + 2), ...d];
export const JFIF = marcador(0xe0, [...Buffer.from('JFIF\0'), 1, 1, 0, 0, 1, 0, 1, 0, 0]);
export const adobe = (t) => marcador(0xee, [...Buffer.from('Adobe'), 0, 100, 0, 0, 0, 0, t]);
/** EXIF con solo la orientación. */
export const tiff = (n, grande) => grande ? [...Buffer.from('MM'), 0, 42, 0, 0, 0, 8, 0, 1, 1, 0x12, 0, 3, 0, 0, 0, 1, 0, n, 0, 0, 0, 0, 0, 0] : [...Buffer.from('II'), 42, 0, 8, 0, 0, 0, 1, 0, 0x12, 1, 3, 0, 1, 0, 0, 0, n, 0, 0, 0, 0, 0, 0, 0];
export const exif = (n, grande) => marcador(0xe1, [...Buffer.from('Exif\0\0'), ...tiff(n, grande)]);

// ------------------------------------------------------------------ perfiles de color
/** Primarios en XYZ con blanco D50, por columnas: rojo, verde y azul. */
export const SRGB = [[0.4361, 0.2225, 0.0139], [0.3851, 0.7169, 0.0971], [0.1431, 0.0606, 0.7141]];
export const P3 = [[0.5151, 0.2412, -0.0011], [0.292, 0.6922, 0.0419], [0.1571, 0.0666, 0.7841]];
export const ADOBE_RGB = [[0.6097, 0.3111, 0.0195], [0.2053, 0.6257, 0.0609], [0.1492, 0.0632, 0.7446]];
/** Perfil ICC de matriz, o de grises sin primarios. La curva es un exponente, los cinco parámetros de `para` o una tabla. */
export function icc(primarios, curva) {
  const s15 = (v) => b32(Math.round(v * 65536)), nombre = (t) => [...Buffer.from(t, 'latin1')], cero = [0, 0, 0, 0];
  const c = !Array.isArray(curva) ? [...nombre('curv'), ...cero, ...b32(1), ...b16(Math.round(curva * 256))] : curva.length === 5 ? [...nombre('para'), ...cero, ...b16(3), 0, 0, ...curva.flatMap(s15)] : [...nombre('curv'), ...cero, ...b32(curva.length), ...curva.flatMap(b16)];
  const xyz = (v) => [...nombre('XYZ '), ...cero, ...v.flatMap(s15)], texto = [...nombre('mluc'), ...cero, ...b32(1), ...b32(12), ...nombre('esES'), ...b32(2), ...b32(28), 0, 80];
  const etiquetas = [['desc', texto], ['cprt', texto], ['wtpt', xyz([0.9642, 1, 0.8249])], ...(primarios ? [['rXYZ', xyz(primarios[0])], ['gXYZ', xyz(primarios[1])], ['bXYZ', xyz(primarios[2])], ['rTRC', c], ['gTRC', c], ['bTRC', c]] : [['kTRC', c]])];
  const lista = [], cuerpo = []; let p = 128 + 4 + 12 * etiquetas.length;
  for (const [n, d] of etiquetas) { while (d.length % 4) d.push(0); lista.push(...nombre(n), ...b32(p), ...b32(d.length)); cuerpo.push(...d); p += d.length; }
  const cab = [...b32(p), ...cero, 4, 0x30, 0, 0, ...nombre('mntr'), ...nombre(primarios ? 'RGB ' : 'GRAY'), ...nombre('XYZ '), ...b16(2026), 0, 1, 0, 1, 0, 0, 0, 0, 0, 0, ...nombre('acsp'), ...cero, ...cero, ...cero, ...cero, ...cero, ...cero, ...cero, ...[0.9642, 1, 0.8249].flatMap(s15)];
  while (cab.length < 128) cab.push(0);
  return Buffer.from([...cab, ...b32(etiquetas.length), ...lista, ...cuerpo]);
}
