#!/usr/bin/env node
// Contrasta las respuestas de Node en crates/js/tests/conformidad con otros dos motores: JavaScriptCore, que viene con macOS y no
// comparte código con V8, y el Chromium del oráculo, que es V8 de otra versión y con otros datos de ICU.
//
//   node herramientas/js-casos-motores.mjs jsc      [--mensajes] [tema o tema/caso.js...]
//   node herramientas/js-casos-motores.mjs chromium [--mensajes] [...]        necesita el oráculo en marcha
//
// Una diferencia no es un fallo del caso: dice que lo esperado depende de V8, de su versión o de sus tablas. Sirve para descubrir
// normas mal entendidas y casos frágiles. Sin --mensajes no cuentan los textos de los errores, que cada motor escribe a su manera.
import { execFile } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const AQUI = dirname(fileURLToPath(import.meta.url)), RAIZ = resolve(AQUI, '../crates/js/tests/conformidad'), AYUDA = join(RAIZ, 'ayuda.js');
const JSC = '/System/Library/Frameworks/JavaScriptCore.framework/Versions/Current/Helpers/jsc';
const args = process.argv.slice(2), motor = args[0], mensajes = args.includes('--mensajes');
const pedidos = args.slice(1).filter((a) => a !== '--mensajes');

const casos = [];
const buscar = (p) => {
  if (statSync(p).isFile()) { if (p !== AYUDA) casos.push(p); }
  else if (existsSync(join(p, 'principal.mjs'))) casos.push(join(p, 'principal.mjs'));
  else for (const n of readdirSync(p).sort()) if (n.endsWith('.js') || !n.includes('.')) buscar(join(p, n));
};
for (const p of pedidos.length ? pedidos : ['.']) buscar(resolve(RAIZ, p));

const correr = (orden, a, opciones = {}) => new Promise((ok) => execFile(orden, a, { timeout: 20_000, maxBuffer: 1 << 26, ...opciones }, (error, salida, avisos) => ok({ error, salida, avisos })));

async function conJsc(f) {
  // `print` ya existe en jsc. Sin --useConcurrentJIT=0 las diferencias de planificación no se notan, pero el arranque es más lento.
  const { salida, avisos, error } = await correr(JSC, ['--useConcurrentJIT=0', AYUDA, f], { env: { ...process.env, TZ: 'America/Bogota', LANG: 'es_CO.UTF-8' } });
  return salida + (error ? `[jsc] ${(avisos || error.message).trim().split('\n')[0]}\n` : '');
}

// Una sola página ejecuta muchos programas, cada uno en su propio marco: así son pocas consultas a un oráculo que comparte todo el equipo.
async function conChromium(fs) {
  const dir = mkdtempSync(join(tmpdir(), 'js-casos-')), salidas = new Map();
  try {
    for (let i = 0; i < fs.length; i += 60) {
      const lote = fs.slice(i, i + 60), datos = lote.map((f) => [relative(RAIZ, f), f.endsWith('.mjs') ? null : readFileSync(f, 'utf8'), pathToFileURL(f).href]);
      const pagina = join(dir, `lote${i}.html`), json = (x) => JSON.stringify(x).replace(/</g, '\\u003c');
      writeFileSync(pagina, `<!DOCTYPE html><meta charset=utf-8><body><script>
const AYUDA = ${json(readFileSync(AYUDA, 'utf8'))}, CASOS = ${json(datos)};
async function correr() {
  const todo = {};
  for (const [nombre, texto, url] of CASOS) {
    const marco = document.createElement('iframe'); document.body.append(marco);
    const w = marco.contentWindow, lineas = []; w.print = (s) => lineas.push(s);
    w.onerror = (m, u, l, c, e) => { w.log('sin capturar', e); return true; };
    const poner = (atributos, t) => { const s = w.document.createElement('script'); Object.assign(s, atributos); if (t !== undefined) s.textContent = t; w.document.head.append(s); return s; };
    poner({}, AYUDA);
    if (texto === null) await new Promise((ok) => { const s = poner({ type: 'module', src: url }); s.onload = s.onerror = ok; });
    else poner({}, texto);
    await new Promise((ok) => setTimeout(ok));
    todo[nombre] = lineas.map((l) => l + '\\n').join(''); marco.remove();
  }
  return todo;
}
</script>`);
      const { salida, avisos } = await correr(process.execPath, [join(AQUI, 'oraculo.mjs'), 'evaluar', pagina, 'correr()'], { timeout: 60_000 });
      if (avisos) { console.error(avisos.trim()); process.exitCode = 1; continue; }
      const r = JSON.parse(salida);
      for (const f of lote) salidas.set(f, r[relative(RAIZ, f)]);
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
  return salidas;
}

// «TypeError: texto» se queda en «TypeError» y se quita lo que cada motor añade a los errores de sintaxis.
const limpiar = (t) => (mensajes ? t : t.replace(/\b(\w*Error)\b: .*$/gm, '$1'));
const comparar = (f, otra) => {
  const nuestra = readFileSync(f.replace(/\.m?js$/, '.txt'), 'utf8'), a = limpiar(nuestra).split('\n'), b = limpiar(otra ?? '').split('\n');
  if (a.join('\n') === b.join('\n')) return false;
  console.log('### ' + relative(RAIZ, f));
  let bloque = '', dichas = 0;
  for (let i = 0; i < Math.max(a.length, b.length) && dichas < 6; i++) {
    if (a[i]?.startsWith('— ')) bloque = a[i];
    if (a[i] === b[i]) continue;
    if (bloque) { console.log(bloque); bloque = ''; }
    console.log(`  node: ${(a[i] ?? '<fin>').slice(0, 300)}\n  ${motor}: ${(b[i] ?? '<fin>').slice(0, 300)}`); dichas++;
    if (a.length !== b.length && dichas > 1) break;
  }
  return true;
};

let distintos = 0;
if (motor === 'jsc') {
  if (!existsSync(JSC)) throw new Error('este sistema no trae jsc');
  const salidas = new Map(), cola = [...casos];
  await Promise.all(Array.from({ length: 4 }, async () => { while (cola.length) { const f = cola.shift(); salidas.set(f, await conJsc(f)); } }));
  for (const f of casos) distintos += comparar(f, salidas.get(f));
} else if (motor === 'chromium') {
  const salidas = await conChromium(casos);
  for (const f of casos) if (salidas.has(f)) distintos += comparar(f, salidas.get(f));
} else { console.error('uso: node herramientas/js-casos-motores.mjs {jsc|chromium} [--mensajes] [tema o caso...]'); process.exit(2); }
console.log(`${casos.length} casos, ${distintos} distintos en ${motor}`);
