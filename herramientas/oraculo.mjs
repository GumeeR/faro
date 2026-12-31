#!/usr/bin/env node
// Oráculo: un Chromium de verdad, sin ventana, sin internet y con un perfil de usar y tirar.
//
//   node herramientas/oraculo.mjs servir                    arranca el servidor; no hace falta: las demás órdenes lo arrancan solas
//   node herramientas/oraculo.mjs geometria  a.html [...]   cajas de todos los elementos, en JSON
//   node herramientas/oraculo.mjs dom        a.html         árbol DOM en el formato de html5lib
//   node herramientas/oraculo.mjs estilos    a.html SELECTOR prop [prop...]
//   node herramientas/oraculo.mjs evaluar    a.html 'expresión JS (puede ser una promesa)'
//   node herramientas/oraculo.mjs captura    a.html salida.png
//   node herramientas/oraculo.mjs dorar {geometria|dom|registro|captura} carpeta/   escribe la respuesta junto a cada página
//   node herramientas/oraculo.mjs parar
//
// Opciones: --ancho 800 --alto 600 --escala 1. El HTML puede ser `-` para leerlo de la entrada estándar.
// El servidor atiende dos páginas a la vez y se cierra solo a los dos minutos sin trabajo: el navegador ocupa mucha memoria.
// Solo sirve para generar datos de referencia: ni el navegador ni sus pruebas lo necesitan para funcionar.
import { spawn } from 'node:child_process';
import { createServer } from 'node:http';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, renameSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { GEOMETRIA } from './oraculo-geometria.mjs';

const ESTADO = process.env.ORACULO_ESTADO ?? join(tmpdir(), 'faro-oraculo.json');
const CANDIDATOS = [
  process.env.CHROMIUM,
  '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
  '/Applications/Chromium.app/Contents/MacOS/Chromium',
  '/Applications/Brave Browser.app/Contents/MacOS/Brave Browser',
  '/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge',
  '/usr/bin/chromium', '/usr/bin/google-chrome',
].filter(Boolean);

// ------------------------------------------------------------------ guiones que corren dentro de la página
const DOM = `(() => {
  const L = [], NS = { 'http://www.w3.org/2000/svg': 'svg ', 'http://www.w3.org/1998/Math/MathML': 'math ' };
  const AN = { 'http://www.w3.org/1999/xlink': 'xlink ', 'http://www.w3.org/XML/1998/namespace': 'xml ', 'http://www.w3.org/2000/xmlns/': 'xmlns ' };
  const ver = (n, k) => { const p = '| ' + '  '.repeat(k);
    if (n.nodeType === 10) L.push(p + '<!DOCTYPE ' + n.name + (n.publicId || n.systemId ? ' "' + n.publicId + '" "' + n.systemId + '"' : '') + '>');
    else if (n.nodeType === 8) L.push(p + '<!-- ' + n.data + ' -->');
    else if (n.nodeType === 3) L.push(p + '"' + n.data + '"');
    else if (n.nodeType === 1) { L.push(p + '<' + (NS[n.namespaceURI] ?? '') + n.localName + '>');
      const a = [...n.attributes].map((t) => [(AN[t.namespaceURI] ?? '') + (t.namespaceURI ? t.localName : t.name), t.value]);
      a.sort((x, y) => (x[0] < y[0] ? -1 : x[0] > y[0] ? 1 : 0));
      for (const [c, v] of a) L.push(p + '  ' + c + '="' + v + '"');
      if (n.localName === 'template' && n.content) { L.push(p + '  content'); for (const h of n.content.childNodes) ver(h, k + 2); }
      for (const h of n.childNodes) ver(h, k + 1); } };
  for (const h of document.childNodes) ver(h, 0);
  return L.join('\\n');
})()`;

// ------------------------------------------------------------------ cliente CDP mínimo
class PlazoAgotado extends Error {}
class Cdp {
  #id = 0; #esperan = new Map(); #oyentes = new Set();
  static async conectar(url) { const c = new Cdp(); c.ws = new WebSocket(url);
    await new Promise((ok, ko) => { c.ws.onopen = ok; c.ws.onerror = () => ko(new Error('no conecta con ' + url)); });
    c.ws.onmessage = (m) => { const d = JSON.parse(m.data);
      if (d.id) { const p = c.#esperan.get(d.id); c.#esperan.delete(d.id); d.error ? p?.ko(new Error(d.error.message)) : p?.ok(d.result); }
      else for (const f of c.#oyentes) f(d); };
    return c; }
  enviar(method, params = {}, sessionId) { const id = ++this.#id;
    return new Promise((ok, ko) => { this.#esperan.set(id, { ok, ko }); this.ws.send(JSON.stringify({ id, method, params, sessionId })); }); }
  esperar(sessionId, method, ms) { return new Promise((ok, ko) => {
    const t = setTimeout(() => { this.#oyentes.delete(f); ko(new PlazoAgotado(`plazo agotado esperando ${method}`)); }, ms);
    const f = (d) => { if (d.sessionId === sessionId && d.method === method) { clearTimeout(t); this.#oyentes.delete(f); ok(d.params); } };
    this.#oyentes.add(f); }); }
}

async function servir() {
  const binario = CANDIDATOS.find((b) => existsSync(b));
  if (!binario) throw new Error('no encuentro ningún Chromium; indica la ruta en la variable CHROMIUM');
  const perfil = mkdtempSync(join(tmpdir(), 'faro-oraculo-'));
  const hijo = spawn('nice', ['-n', '10', binario, '--headless=new', `--user-data-dir=${perfil}`, '--remote-debugging-port=0', '--use-mock-keychain',
    '--password-store=basic', '--no-first-run', '--no-default-browser-check', '--disable-background-networking', '--disable-component-update',
    '--disable-sync', '--disable-extensions', '--disable-breakpad', '--disable-crash-reporter', `--crash-dumps-dir=${perfil}`, '--mute-audio',
    '--hide-scrollbars', '--force-device-scale-factor=1', '--force-color-profile=srgb', '--allow-file-access-from-files',
    '--js-flags=--max-old-space-size=512', '--font-render-hinting=none', '--lang=es',
    // Nada sale a internet: solo resuelve la propia máquina.
    '--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1 , EXCLUDE localhost', 'about:blank'], { stdio: 'ignore' });
  const activo = join(perfil, 'DevToolsActivePort');
  for (let i = 0; !existsSync(activo); i++) { if (i > 150) throw new Error('Chromium no arranca'); await new Promise((r) => setTimeout(r, 100)); }
  await new Promise((r) => setTimeout(r, 100));
  const [puerto, camino] = readFileSync(activo, 'utf8').split('\n');
  const cdp = await Cdp.conectar(`ws://127.0.0.1:${puerto}${camino}`);

  // Una página que no contesta está perdida: nada interrumpe un bucle dentro del propio navegador. Se cierra y se abre otra; si
  // volviera a la reserva, dos casos así dejarían sin servicio a todos los demás.
  const libres = [], cola = []; let creadas = 0; const MAX = 2, PLAZO = 15_000, OCIO = 120_000;
  const nueva = async () => { const { targetId } = await cdp.enviar('Target.createTarget', { url: 'about:blank' });
    const { sessionId } = await cdp.enviar('Target.attachToTarget', { targetId, flatten: true });
    await cdp.enviar('Page.enable', {}, sessionId);
    // Sin esto solo una página estaría visible y con foco: en las demás no corren requestAnimationFrame, los observadores ni los sucesos de foco.
    await cdp.enviar('Emulation.setFocusEmulationEnabled', { enabled: true }, sessionId);
    return { targetId, sessionId }; };
  const crear = () => { creadas++; return nueva().catch((e) => { creadas--; throw e; }); };
  const tomar = async () => libres.pop() ?? (creadas < MAX ? crear() : new Promise((ok, ko) => cola.push({ ok, ko })));
  const soltar = (p) => { const s = cola.shift(); s ? s.ok(p) : libres.push(p); };
  const desechar = (p) => { creadas--; cdp.enviar('Target.closeTarget', { targetId: p.targetId }).catch(() => {});
    const s = cola.shift(); if (s) crear().then(s.ok, s.ko); };

  // El plazo empieza al conseguir página: esperar turno no cuenta.
  const atender = async (pedido) => {
    const p = await tomar(); let reloj, sana = true;
    const plazo = new Promise((_, ko) => { reloj = setTimeout(() => ko(new PlazoAgotado(`plazo agotado (${PLAZO / 1000} s): la página no contesta`)), PLAZO); });
    try { return await Promise.race([usar(p, pedido), plazo]); }
    catch (e) { sana = !(e instanceof PlazoAgotado); throw e; }
    finally { clearTimeout(reloj); sana ? soltar(p) : desechar(p); }
  };
  const usar = async (p, { url, ancho = 800, alto = 600, escala = 1, expresion, captura }) => {
    await cdp.enviar('Emulation.setDeviceMetricsOverride', { width: ancho, height: alto, deviceScaleFactor: escala, mobile: false }, p.sessionId);
    const carga = cdp.esperar(p.sessionId, 'Page.loadEventFired', PLAZO);
    carga.catch(() => {}); // Si algo falla antes de esperarla, su rechazo no debe tirar el servidor.
    const nav = await cdp.enviar('Page.navigate', { url }, p.sessionId);
    if (nav.errorText) throw new Error(nav.errorText);
    await carga;
    if (captura) {
      await cdp.enviar('Runtime.evaluate', { expression: `document.fonts.ready.then(() => Promise.all([...document.images].map((i) => i.decode?.().catch(() => {}))))`, awaitPromise: true, timeout: 8000 }, p.sessionId);
      const { data } = await cdp.enviar('Page.captureScreenshot', { format: 'png', clip: { x: 0, y: 0, width: ancho, height: alto, scale: 1 } }, p.sessionId); return { png: data }; }
    const espera = `document.fonts.ready.then(async () => { const v = await (${expresion}); return JSON.stringify(v === undefined ? null : v); })`;
    const r = await cdp.enviar('Runtime.evaluate', { expression: espera, awaitPromise: true, returnByValue: true, timeout: 8000 }, p.sessionId);
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
    return { valor: JSON.parse(r.result.value) };
  };

  let enCurso = 0, ocioso;
  const descansar = () => { clearTimeout(ocioso); if (!enCurso) ocioso = setTimeout(() => cerrar(), OCIO); };
  const servidor = createServer((q, s) => { let t = ''; q.on('data', (d) => (t += d)); q.on('end', async () => {
    if (q.url === '/parar') { s.end('{}'); cerrar(); return; }
    if (q.url === '/vivo') { s.end('{}'); return; }
    enCurso++; clearTimeout(ocioso);
    try { s.end(JSON.stringify(await atender(JSON.parse(t)))); }
    catch (e) { s.statusCode = 500; s.end(JSON.stringify({ error: e.message })); }
    finally { enCurso--; descansar(); } }); });
  let cerrando = false;
  const cerrar = () => { cerrando = true; hijo.kill('SIGKILL'); };
  process.on('SIGINT', cerrar); process.on('SIGTERM', cerrar);
  // El perfil se borra cuando el navegador ya no está: antes, sus procesos hijos aún escriben en él.
  hijo.on('exit', () => {
    try { if (JSON.parse(readFileSync(ESTADO, 'utf8')).pid === process.pid) rmSync(ESTADO); } catch { /* ya no está, o es de otro oráculo más nuevo */ }
    setTimeout(() => { rmSync(perfil, { recursive: true, force: true, maxRetries: 5 }); process.exit(cerrando ? 0 : 1); }, 300); });
  servidor.listen(0, '127.0.0.1', () => { const { port } = servidor.address(); descansar();
    // Se escribe aparte y se cambia de nombre: nadie puede leerlo a medias.
    mkdirSync(dirname(ESTADO), { recursive: true });
    writeFileSync(ESTADO + '.nuevo', JSON.stringify({ puerto: port, pid: process.pid, navegador: hijo.pid })); renameSync(ESTADO + '.nuevo', ESTADO);
    console.log(`oráculo listo en http://127.0.0.1:${servidor.address().port} (${binario.split('/').pop()})`); });
}

// ------------------------------------------------------------------ cliente
const llamar = async (cuerpo, ruta) => { const { puerto } = JSON.parse(readFileSync(ESTADO, 'utf8'));
  return (await fetch(`http://127.0.0.1:${puerto}${ruta}`, { method: 'POST', body: JSON.stringify(cuerpo) })).json(); };
const vivo = () => llamar({}, '/vivo').then(() => true, () => false);
// Arranca el servidor si hace falta. El cerrojo evita que varias órdenes a la vez arranquen varios navegadores.
async function asegurar() {
  if (await vivo()) return;
  const cerrojo = ESTADO + '.cerrojo'; mkdirSync(dirname(ESTADO), { recursive: true });
  let mio = false;
  try { if (Date.now() - statSync(cerrojo).mtimeMs > 40_000) rmSync(cerrojo, { recursive: true }); } catch { /* no hay cerrojo */ }
  try { mkdirSync(cerrojo); mio = true; } catch { /* lo está arrancando otro */ }
  if (mio) spawn(process.execPath, [fileURLToPath(import.meta.url), 'servir'], { detached: true, stdio: 'ignore' }).unref();
  try { for (let i = 0; !(await vivo()); i++) { if (i > 150) throw new Error('el navegador de referencia no arranca'); await new Promise((r) => setTimeout(r, 150)); } }
  finally { if (mio) rmSync(cerrojo, { recursive: true, force: true }); }
}
let listo;
async function pedir(cuerpo, ruta = '/') {
  if (ruta === '/') await (listo ??= asegurar());
  // Si se ha cerrado por ocioso justo ahora, se arranca otro y se repite.
  const r = await llamar(cuerpo, ruta).catch(async (e) => { if (ruta !== '/') throw e; listo = undefined; await (listo ??= asegurar()); return llamar(cuerpo, ruta); });
  if (r.error) throw new Error(r.error);
  return r;
}
const args = process.argv.slice(2), op = { ancho: 800, alto: 600, escala: 1 }, pos = [];
for (let i = 0; i < args.length; i++) { const m = /^--(ancho|alto|escala)$/.exec(args[i]); m ? (op[m[1]] = Number(args[++i])) : pos.push(args[i]); }
const [orden, ...resto] = pos;
const aUrl = (f) => f === '-' ? 'data:text/html;charset=utf-8,' + encodeURIComponent(readFileSync(0, 'utf8')) : /^(https?|data|file):/.test(f) ? f : pathToFileURL(resolve(f)).href;
// Escribe, junto a cada página de una carpeta y de sus subcarpetas, lo que contesta Chromium.
async function dorar(que, dir) {
  const TIPOS = { geometria: ['.json', GEOMETRIA], dom: ['.dom', DOM], registro: ['.txt', 'registro.terminado()'], captura: ['.png'] };
  if (!TIPOS[que] || !dir) throw new Error('uso: dorar {geometria|dom|registro|captura} carpeta/');
  const [extension, expresion] = TIPOS[que];
  const paginas = readdirSync(dir, { recursive: true }).filter((f) => /\.(html|svg|xhtml)$/.test(f)).map((f) => join(dir, f)).sort();
  let mal = 0;
  await Promise.all(paginas.map(async (f) => { try {
    // Un comentario al principio de la página puede pedir otra ventana: <!-- ventana 320x240@2 -->
    const m = /<!--\s*ventana (\d+)x(\d+)(?:@([\d.]+))?\s*-->/.exec(readFileSync(f, 'utf8').slice(0, 400));
    const v = m ? { ancho: +m[1], alto: +m[2], escala: +(m[3] ?? 1) } : {};
    const r = await pedir({ ...op, ...v, url: aUrl(f), ...(expresion ? { expresion } : { captura: true }) });
    const salida = f.replace(/\.\w+$/, extension);
    writeFileSync(salida, r.png ? Buffer.from(r.png, 'base64') : (typeof r.valor === 'string' ? r.valor : JSON.stringify(r.valor)) + '\n');
  } catch (e) { mal++; console.error(f, e.message); } }));
  console.log(`${paginas.length - mal} de ${paginas.length} archivos dorados`); if (mal) process.exitCode = 1;
}
try {
  if (orden === 'servir') await servir();
  else if (orden === 'parar') { if (await vivo()) await pedir({}, '/parar'); }
  else if (orden === 'geometria') for (const f of resto) console.log(JSON.stringify((await pedir({ ...op, url: aUrl(f), expresion: GEOMETRIA })).valor));
  else if (orden === 'dom') console.log((await pedir({ ...op, url: aUrl(resto[0]), expresion: DOM })).valor);
  else if (orden === 'evaluar') console.log(JSON.stringify((await pedir({ ...op, url: aUrl(resto[0]), expresion: resto[1] })).valor, null, 1));
  else if (orden === 'estilos') { const [f, sel, ...props] = resto;
    const e = `[...document.querySelectorAll(${JSON.stringify(sel)})].map((n) => { const c = getComputedStyle(n); return Object.fromEntries(${JSON.stringify(props)}.map((p) => [p, c.getPropertyValue(p)])); })`;
    console.log(JSON.stringify((await pedir({ ...op, url: aUrl(f), expresion: e })).valor, null, 1)); }
  else if (orden === 'captura') { writeFileSync(resto[1], Buffer.from((await pedir({ ...op, url: aUrl(resto[0]), captura: true })).png, 'base64')); console.log(resto[1]); }
  else if (orden === 'dorar') await dorar(...resto);
  else { console.error(readFileSync(new URL(import.meta.url), 'utf8').split('\n').slice(1, 15).map((l) => l.replace(/^\/\/ ?/, '')).join('\n')); process.exitCode = 2; }
} catch (e) { console.error('oráculo:', e.message); process.exitCode = 1; }
