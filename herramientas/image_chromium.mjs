// Pregunta a Chromium cómo decodifica unos archivos de imagen.
//
// `decodificar([[nombre, bytes], …])` devuelve por cada uno { ancho, alto, duraciones, vueltas, pixeles } o { error }. Los píxeles son RGBA de
// todos los fotogramas, seguidos y sin premultiplicar. Con `lienzo` usa <img> y un canvas en vez de ImageDecoder: solo da el primer fotograma y
// los semitransparentes pierden precisión, pero es lo que se ve en una página, también con archivos a medias.
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const TIPOS = { png: 'image/png', apng: 'image/png', jpg: 'image/jpeg', jpeg: 'image/jpeg', gif: 'image/gif', webp: 'image/webp', bmp: 'image/bmp', ico: 'image/x-icon', cur: 'image/x-icon' };

const PAGINA = `
const base64 = (u8) => { let s = ''; for (let i = 0; i < u8.length; i += 32768) s += String.fromCharCode(...u8.subarray(i, i + 32768)); return btoa(s); };
const bytes = (t) => Uint8Array.from(atob(t), (c) => c.charCodeAt(0));
async function conDecodificador(tipo, datos) {
  const d = new ImageDecoder({ type: tipo, data: datos, preferAnimation: true });
  await d.tracks.ready; await d.completed;
  const pista = d.tracks.selectedTrack, n = pista.frameCount, trozos = [], duraciones = [];
  let ancho = 0, alto = 0;
  for (let i = 0; i < n; i++) {
    const { image } = await d.decode({ frameIndex: i });
    ancho = image.displayWidth; alto = image.displayHeight;
    const buf = new Uint8Array(ancho * alto * 4);
    await image.copyTo(buf, { format: 'RGBA', colorSpace: 'srgb' });
    trozos.push(buf); duraciones.push(image.duration / 1000); image.close();
  }
  const todo = new Uint8Array(trozos.reduce((a, t) => a + t.length, 0)); let p = 0;
  for (const t of trozos) { todo.set(t, p); p += t.length; }
  return { ancho, alto, duraciones, vueltas: pista.repetitionCount === Infinity ? null : pista.repetitionCount + 1, pixeles: base64(todo) };
}
async function conLienzo(tipo, datos) {
  const img = new Image(); img.src = URL.createObjectURL(new Blob([datos], { type: tipo }));
  await new Promise((ok) => { img.onload = ok; img.onerror = ok; });
  const ancho = img.naturalWidth, alto = img.naturalHeight;
  if (!ancho) return { error: 'no se ve' };
  const c = new OffscreenCanvas(ancho, alto), x = c.getContext('2d', { willReadFrequently: true });
  try { x.drawImage(img, 0, 0); } catch (e) { return { error: String(e) }; }
  return { ancho, alto, pixeles: base64(new Uint8Array(x.getImageData(0, 0, ancho, alto).data.buffer)) };
}
async function todos(lienzo) {
  const r = [];
  for (const [tipo, texto] of CASOS) { try { r.push(await (lienzo ? conLienzo : conDecodificador)(tipo, bytes(texto))); } catch (e) { r.push({ error: String(e) }); } }
  return JSON.stringify(r);
}`;

export function decodificar(archivos, { lienzo = false } = {}) {
  const carpeta = mkdtempSync(join(tmpdir(), 'faro-image-')), salida = [];
  try {
    // De poco en poco: el navegador no debe tener demasiadas imágenes en memoria.
    for (let i = 0; i < archivos.length; i += 60) {
      const casos = archivos.slice(i, i + 60).map(([nombre, datos]) => [TIPOS[nombre.split('.').at(-1).toLowerCase()], Buffer.from(datos).toString('base64')]);
      const pagina = join(carpeta, 'pagina.html');
      writeFileSync(pagina, `<!DOCTYPE html><meta charset=utf-8><script>const CASOS=${JSON.stringify(casos)};${PAGINA}</script>`);
      const texto = execFileSync('node', [fileURLToPath(new URL('./oraculo.mjs', import.meta.url)), 'evaluar', pagina, `todos(${lienzo})`], { maxBuffer: 1 << 29, encoding: 'utf8' });
      let r = JSON.parse(texto); if (typeof r === 'string') r = JSON.parse(r);
      salida.push(...r);
    }
  } finally { rmSync(carpeta, { recursive: true, force: true }); }
  return salida.map((r) => (r.pixeles === undefined ? r : { ...r, pixeles: Buffer.from(r.pixeles, 'base64') }));
}

/** Compara con lo que escribió el ejemplo `decodificar volcar`. Devuelve la mayor diferencia y cuántos canales difieren. */
export function comparar(a, b) {
  let maxima = 0, distintos = 0, donde = -1;
  for (let i = 0; i < a.length; i++) { const d = Math.abs(a[i] - b[i]); if (d) { distintos++; if (d > maxima) { maxima = d; donde = i; } } }
  return { maxima, distintos, donde };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  // node image_chromium.mjs [--lienzo] carpeta-volcada archivo…
  const args = process.argv.slice(2), lienzo = args[0] === '--lienzo'; if (lienzo) args.shift();
  const [volcado, ...rutas] = args, nombre = (r) => r.split('/').at(-1);
  const r = decodificar(rutas.map((x) => [nombre(x), readFileSync(x)]), { lienzo });
  rutas.forEach((ruta, i) => {
    const mio = JSON.parse(readFileSync(join(volcado, nombre(ruta) + '.json'))), suyo = r[i], notas = [];
    if (mio.error || suyo.error) { if (!mio.error !== !suyo.error) console.log(`${nombre(ruta)}: Faro ${mio.error ?? 'la abre'}; Chromium ${suyo.error ?? 'la abre'}`); return; }
    let pixeles = readFileSync(join(volcado, nombre(ruta) + '.rgba'));
    if (lienzo) pixeles = pixeles.subarray(0, mio.width * mio.height * 4);
    if (mio.width !== suyo.ancho || mio.height !== suyo.alto) notas.push(`mide ${mio.width}×${mio.height} y en Chromium ${suyo.ancho}×${suyo.alto}`);
    if (!mio.dimensions) notas.push('dimensions() no coincide con decode()');
    if (!lienzo) {
      if (mio.durations.length > 1 && String(mio.durations) !== String(suyo.duraciones)) notas.push(`duraciones ${mio.durations} y ${suyo.duraciones}`);
      if (mio.durations.length !== suyo.duraciones.length) notas.push(`fotogramas ${mio.durations.length} y ${suyo.duraciones.length}`);
      if (mio.durations.length > 1 && mio.plays !== suyo.vueltas) notas.push(`vueltas ${mio.plays} y ${suyo.vueltas}`);
    }
    if (pixeles.length === suyo.pixeles.length) {
      // Se compara premultiplicado, que es como lo guarda Chromium y como se ve.
      const pre = (b) => { const o = Buffer.from(b); for (let k = 0; k < o.length; k += 4) for (let c = 0; c < 3; c++) o[k + c] = Math.round(o[k + c] * o[k + 3] / 255); return o; };
      const a = pre(pixeles), b = pre(suyo.pixeles), d = comparar(a, b);
      if (d.maxima) { const p = d.donde >> 2, w = mio.width, h = mio.height; notas.push(`${d.distintos} canales distintos de ${a.length}, máximo ${d.maxima}, en fotograma ${Math.floor(p / (w * h))} (${p % w}, ${Math.floor(p / w) % h}): ${[...pixeles.subarray(p * 4, p * 4 + 4)]} y ${[...suyo.pixeles.subarray(p * 4, p * 4 + 4)]}`); }
    }
    console.log(`${nombre(ruta)}: ${notas.length ? notas.join('; ') : 'igual'}`);
  });
}
