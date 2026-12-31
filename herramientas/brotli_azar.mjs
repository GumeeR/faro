// Fabrica flujos de Brotli válidos pero retorcidos: códigos al azar de todas las formas, muchos tipos de bloque, mapas de contextos con
// repeticiones y «mover al frente», palabras del diccionario con cualquier transformación, metadatos y metabloques sin comprimir.
// Un compresor de verdad apenas usa nada de esto. Lo que significa cada flujo lo decide el descompresor de Node, no este archivo.
import { Bits, bitsDeAlfabeto, cuantos } from './brotli_flujos.mjs';
import { BITS, transformar } from './brotli_diccionario.mjs';

const ORDEN = [1, 2, 3, 4, 0, 5, 17, 6, 16, 7, 8, 9, 10, 11, 12, 13, 14, 15];
const CODIGO_LONGITUD = { 0: [0, 2], 3: [2, 2], 4: [1, 2], 2: [3, 3], 1: [7, 4], 5: [15, 4] };
const INSERTAR = [[0, 0], [1, 0], [2, 0], [3, 0], [4, 0], [5, 0], [6, 1], [8, 1], [10, 2], [14, 2], [18, 3], [26, 3], [34, 4], [50, 4], [66, 5], [98, 5], [130, 6], [194, 7], [322, 8], [578, 9], [1090, 10], [2114, 12], [6210, 14], [22594, 24]];
const COPIAR = [[2, 0], [3, 0], [4, 0], [5, 0], [6, 0], [7, 0], [8, 0], [9, 0], [10, 1], [12, 1], [14, 2], [18, 2], [22, 3], [30, 3], [38, 4], [54, 4], [70, 5], [102, 5], [134, 6], [198, 7], [326, 8], [582, 9], [1094, 10], [2118, 24]];
const CELDAS = [[0, 0], [0, 8], [0, 0], [0, 8], [8, 0], [8, 8], [0, 16], [16, 0], [8, 16], [16, 8], [16, 16]];
const DURACION = [[1, 2], [5, 2], [9, 2], [13, 2], [17, 3], [25, 3], [33, 3], [41, 3], [49, 4], [65, 4], [81, 4], [97, 4], [113, 5], [145, 5], [177, 5], [209, 5], [241, 6], [305, 6], [369, 7], [497, 8], [753, 9], [1265, 10], [2289, 11], [4337, 12], [8433, 13], [16625, 24]];
const CORTAS = [[0, 0], [1, 0], [2, 0], [3, 0], [0, -1], [0, 1], [0, -2], [0, 2], [0, -3], [0, 3], [1, -1], [1, 1], [1, -2], [1, 2], [1, -3], [1, 3]];

/** xorshift: el mismo flujo para la misma semilla. */
export function azar(semilla) {
  let x = (semilla * 2654435761 + 12345) >>> 0 || 1;
  const f = () => { x ^= x << 13; x >>>= 0; x ^= x >>> 17; x ^= x << 5; x >>>= 0; return x / 4294967296; };
  f.hasta = (n) => Math.floor(f() * n);
  return f;
}
const inverso = (v, n) => { let r = 0; for (let i = 0; i < n; i++) r |= ((v >> i) & 1) << (n - 1 - i); return r; };

function canonico(longitudes) {
  const codigos = []; let c = 0;
  for (let l = 1; l <= 15; l++) { for (let s = 0; s < longitudes.length; s++) if (longitudes[s] === l) codigos[s] = [inverso(c++, l), l]; c <<= 1; }
  return codigos;
}

/** Reparte el espacio de códigos entre `n` hojas partiendo hojas al azar. */
function arbol(r, n, max) {
  const l = [0];
  while (l.length < n) { const c = l.map((x, i) => (x < max ? i : -1)).filter((i) => i >= 0); const i = r() < 0.5 ? c[r.hasta(c.length)] : c.reduce((a, b) => (l[b] < l[a] ? b : a)); l[i]++; l.push(l[i]); }
  return l;
}

/** Escribe un código al azar para el alfabeto y devuelve sus símbolos. */
function codigo(b, r, alfabeto, maximo = 40) {
  const n = Math.min(alfabeto, r() < 0.4 ? 1 + r.hasta(4) : 2 + r.hasta(maximo));
  const elegidos = new Set();
  while (elegidos.size < n) elegidos.add(r() < 0.5 ? r.hasta(alfabeto) : r.hasta(Math.min(alfabeto, 80)));
  let s = [...elegidos];
  const longitudes = new Array(alfabeto).fill(0);
  if (n <= 4 && (n === 1 || r() < 0.7)) {
    const w = bitsDeAlfabeto(alfabeto);
    b.put(1, 2).put(n - 1, 2);
    for (const x of s) b.put(x, w);
    const forma = n === 4 ? r.hasta(2) : 0;
    if (n === 4) b.put(forma, 1);
    [[0], [1, 1], [1, 2, 2], forma ? [1, 2, 3, 3] : [2, 2, 2, 2]][n - 1].forEach((l, i) => { longitudes[s[i]] = l; });
    if (n === 1) return { simbolos: s, escribir: () => {} };
  } else {
    arbol(r, n, 15).forEach((l, i) => { longitudes[s[i]] = l; });
    complejo(b, r, longitudes);
  }
  s = s.sort((x, y) => x - y);
  const c = canonico(longitudes);
  return { simbolos: s, escribir: (b2, x) => b2.put(...c[x]) };
}

function complejo(b, r, longitudes) {
  // Las longitudes, abreviando repeticiones a veces. Al llenarse el espacio no se escribe nada más.
  const items = []; let i = 0, previa = 8;
  const fin = longitudes.findLastIndex((l) => l > 0) + 1;
  while (i < fin) {
    const v = longitudes[i]; let n = 1;
    while (i + n < fin && longitudes[i + n] === v) n++;
    const repetible = v === 0 || v === previa;
    if (n >= 3 && repetible && r() < 0.8) {
      // Una tirada con el mismo código multiplica la anterior: se escribe en base 4 u 8.
      const [cod, bits] = v === 0 ? [17, 3] : [16, 2];
      if (items.at(-1)?.[0] !== cod) {
        const cifras = []; let k = n;
        for (;;) { const m = (k - 3) % (1 << bits); cifras.unshift(m); k = (k - 3 - m) / (1 << bits); if (k === 0) break; k += 2; if (k < 3) { cifras.length = 0; break; } }
        if (cifras.length) { for (const c of cifras) items.push([cod, c, bits]); i += n; continue; }
      }
    }
    items.push([v, 0, 0]); if (v) previa = v; i++;
  }
  const usados = [...new Set(items.map((x) => x[0]))];
  const l2 = new Array(18).fill(0);
  if (usados.length === 1) l2[usados[0]] = 1 + r.hasta(5);
  else arbol(r, usados.length, 5).forEach((l, k) => { l2[usados[k]] = l; });
  let salto = 0;
  if (r() < 0.7) { if (!l2[1] && !l2[2]) salto = l2[3] ? 2 : 3; }
  b.put(salto, 2);
  let espacio = 32;
  for (const s of ORDEN.slice(salto)) { b.put(...CODIGO_LONGITUD[l2[s]]); if (l2[s]) { espacio -= 32 >> l2[s]; if (espacio <= 0) break; } }
  const c = canonico(l2);
  for (const [v, extra, bits] of items) { if (usados.length > 1) b.put(...c[v]); b.put(extra, bits); }
}

/** División en bloques: escribe la cabecera y da una función que cuenta un símbolo más y dice de qué tipo es. */
function bloques(b, r) {
  const tipos = r() < 0.5 ? 1 : 2 + r.hasta(r() < 0.1 ? 200 : 5);
  cuantos(b, tipos);
  if (tipos === 1) return { tipos, siguiente: () => 0 };
  const ct = codigo(b, r, tipos + 2), cd = codigo(b, r, 26, 8);
  let actual = 0, previo = 1, quedan = 0;
  const duracion = () => { const s = cd.simbolos[r.hasta(cd.simbolos.length)], [base, n] = DURACION[s]; const e = r.hasta(2 ** Math.min(n, 12)); cd.escribir(b, s); b.put(e, n); quedan = base + e; };
  duracion();
  return { tipos, siguiente: () => {
    if (quedan === 0) { const s = ct.simbolos[r.hasta(ct.simbolos.length)]; ct.escribir(b, s); const n = s === 0 ? previo : s === 1 ? (actual + 1) % tipos : s - 2; previo = actual; actual = n; duracion(); }
    quedan--; return actual; } };
}

function mapa(b, r, largo) {
  const arboles = r() < 0.4 ? 1 : 2 + r.hasta(r() < 0.1 ? 120 : 6);
  cuantos(b, arboles);
  const m = new Array(largo).fill(0);
  if (arboles === 1) return { arboles, m };
  const tirada = r() < 0.5 ? 0 : 1 + r.hasta(16);
  if (tirada) b.put(1, 1).put(tirada - 1, 4); else b.put(0, 1);
  const c = codigo(b, r, arboles + tirada, 30);
  const cabe = (s, i) => !(s > 0 && s <= tirada) || i + 2 ** s <= largo;
  let i = 0;
  while (i < largo) {
    const s = c.simbolos.filter((x) => cabe(x, i));
    if (!s.length) return null; // este código solo sabe pasarse
    const x = s[r.hasta(s.length)]; c.escribir(b, x);
    if (x > 0 && x <= tirada) { const e = r.hasta(Math.min(2 ** x, largo - i - 2 ** x + 1)); b.put(e, x); i += 2 ** x + e; } else m[i++] = x === 0 ? 0 : x - tirada;
  }
  const imtf = r.hasta(2); b.put(imtf, 1);
  if (imtf) { const o = Array.from({ length: 256 }, (_, k) => k); for (let k = 0; k < largo; k++) { const v = o[m[k]]; o.splice(m[k], 1); o.unshift(v); m[k] = v; } }
  return { arboles, m };
}

/** Un flujo entero. `contexto(modo, p1, p2)` dice el contexto de un literal. */
export function flujo(semilla, contexto) {
  const r = azar(semilla), b = new Bits(), salida = [];
  const ventana = 10 + r.hasta(9);
  if (ventana === 16) b.put(0, 1); else if (ventana === 17) b.put(1, 4).put(0, 3); else if (ventana > 17) b.put(1, 1).put(ventana - 17, 3); else b.put(1, 4).put(ventana - 8, 3);
  const maximo = (1 << ventana) - 16, recientes = [4, 11, 15, 16];
  const metabloques = 1 + r.hasta(4);
  for (let k = 0; k < metabloques; k++) {
    const x = r();
    if (x < 0.12) { const n = r.hasta(300); b.put(0, 1).put(3, 2).put(0, 1); if (n === 0) b.put(0, 2); else if (n <= 256) b.put(1, 2).put(n - 1, 8); else b.put(2, 2).put(n - 1, 16); b.alinear(); for (let i = 0; i < n; i++) b.put(r.hasta(256), 8); continue; }
    if (x < 0.25) { const n = 1 + r.hasta(400); b.put(0, 1).put(0, 2).put(n - 1, 16).put(1, 1).alinear(); for (let i = 0; i < n; i++) { const v = 97 + r.hasta(26); b.put(v, 8); salida.push(v); } continue; }
    // El tamaño del metabloque va delante, así que el cuerpo se escribe aparte y se añade después.
    const c = new Bits(), antes = salida.length;
    if (!metabloque(c, r, salida, recientes, maximo, contexto)) return null;
    const n = salida.length - antes;
    if (n < 1 || n > 1 << 20) return null;
    b.put(0, 1); const v = n - 1, nib = v < 1 << 16 ? 4 : 5; b.put(nib - 4, 2).put(v, nib * 4).put(0, 1);
    c.volcar(b);
  }
  b.put(3, 2);
  return b.fin();
}
Bits.prototype.volcar = function (otro) { const [resto, n] = this.resto(); for (const x of this.bytes) otro.put(x, 8); otro.put(resto, n); };

function metabloque(b, r, salida, recientes, maximo, contexto) {
  const L = bloques(b, r), I = bloques(b, r), D = bloques(b, r);
  const npost = r.hasta(4), directo = r.hasta(16) << npost;
  b.put(npost, 2).put(directo >> npost, 4);
  const modos = Array.from({ length: L.tipos }, () => { const m = r.hasta(4); b.put(m, 2); return m; });
  const ml = mapa(b, r, 64 * L.tipos); if (!ml) return false;
  const md = mapa(b, r, 4 * D.tipos); if (!md) return false;
  const cl = Array.from({ length: ml.arboles }, () => codigo(b, r, 256, 60));
  const ci = Array.from({ length: I.tipos }, () => codigo(b, r, 704, 60));
  const cd = Array.from({ length: md.arboles }, () => codigo(b, r, 16 + directo + (48 << npost), 60));
  const ordenes = 1 + r.hasta(60), inicio = salida.length;
  for (let k = 0; k < ordenes && salida.length - inicio < 60000; k++) {
    const c = ci[I.siguiente()], s = c.simbolos[r.hasta(c.simbolos.length)];
    c.escribir(b, s);
    const [bi, bc] = CELDAS[s >> 6], [i0, ie] = INSERTAR[bi + ((s >> 3) & 7)], [c0, ce] = COPIAR[bc + (s & 7)];
    const xi = r.hasta(2 ** Math.min(ie, 6)), xc = r.hasta(2 ** Math.min(ce, 9)), n = i0 + xi, largo = c0 + xc;
    b.put(xi, ie).put(xc, ce);
    for (let j = 0; j < n; j++) {
      const t = L.siguiente(), cx = contexto(modos[t], salida.at(-1) ?? 0, salida.at(-2) ?? 0), a = cl[ml.m[t * 64 + cx]];
      const v = a.simbolos[r.hasta(a.simbolos.length)]; a.escribir(b, v); salida.push(v);
    }
    // Una orden puede quedarse sin copia si es la última; a veces se acaba así.
    if (k === ordenes - 1 && n > 0 && r() < 0.5) break;
    let distancia = recientes[0], cod = 0;
    if (s >= 128) {
      const a = cd[md.m[D.siguiente() * 4 + Math.min(largo, 5) - 2]];
      cod = a.simbolos[r.hasta(a.simbolos.length)]; a.escribir(b, cod);
      if (cod < 16) distancia = recientes[CORTAS[cod][0]] + CORTAS[cod][1];
      else if (cod < 16 + directo) distancia = cod - 15;
      else {
        const h = cod - 16 - directo, bits = 1 + (h >> (npost + 1)), base = ((2 + ((h >> npost) & 1)) << bits) - 4;
        const x = r.hasta(2 ** Math.min(bits, 17)); b.put(x, bits);
        distancia = ((base + x) << npost) + (h & ((1 << npost) - 1)) + directo + 1;
      }
    }
    if (distancia <= 0) return false;
    const alcance = Math.min(maximo, salida.length);
    if (distancia > alcance) {
      const id = distancia - alcance - 1;
      if (largo < 4 || largo > 24 || id >> BITS[largo] > 120) return false;
      const p = transformar(largo, id);
      if (!p) return false;
      salida.push(...p);
    } else {
      if (cod !== 0) { recientes.unshift(distancia); recientes.length = 4; }
      for (let j = 0; j < largo; j++) salida.push(salida[salida.length - distancia]);
    }
  }
  return salida.length > inicio;
}
