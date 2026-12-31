#!/usr/bin/env node
// Guarda lo que escribe Node con cada programa de crates/js/tests/conformidad: junto a `x.js` queda `x.txt`.
//
//   node herramientas/js-conformidad.mjs [carpeta o archivo...]     vuelve a generar los .txt (todos, si no se indica nada)
//   node herramientas/js-conformidad.mjs --ver [...]                no escribe: enseña qué cambiaría
//
// Los programas corren como guiones en el ámbito global, no como módulos de CommonJS: `var` crea propiedades de `globalThis` y no hay
// `require`. Una carpeta con `principal.mjs` es un solo caso, de módulos, y su resultado queda en `principal.txt`.
import { execFile } from 'node:child_process';
import { readdirSync, readFileSync, statSync, writeFileSync, existsSync } from 'node:fs';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import vm from 'node:vm';

const RAIZ = resolve(dirname(fileURLToPath(import.meta.url)), '../crates/js/tests/conformidad'), AYUDA = join(RAIZ, 'ayuda.js');
const args = process.argv.slice(2);

if (args[0] === '--uno') {
  vm.runInThisContext(readFileSync(AYUDA, 'utf8'), { filename: 'ayuda.js' });
  const f = resolve(args[1]);
  try { f.endsWith('.mjs') ? await import(pathToFileURL(f)) : vm.runInThisContext(readFileSync(f, 'utf8'), { filename: basename(f) }); }
  catch (e) { log('sin capturar', e); }
} else {
  const ver = args.includes('--ver'), casos = [];
  const buscar = (p) => {
    if (statSync(p).isFile()) { if (p !== AYUDA) casos.push(p); }
    else if (existsSync(join(p, 'principal.mjs'))) casos.push(join(p, 'principal.mjs'));
    else for (const n of readdirSync(p).sort()) if (!n.startsWith('.') && (n.endsWith('.js') || !n.includes('.'))) buscar(join(p, n));
  };
  const pedidos = args.filter((a) => a !== '--ver');
  for (const p of pedidos.length ? pedidos : [RAIZ]) buscar(resolve(p));
  let distintos = 0, mal = 0;
  const uno = (f) => new Promise((ok) => execFile(process.execPath, ['--no-warnings', '--stack-size=900', fileURLToPath(import.meta.url), '--uno', f], { timeout: 20_000, maxBuffer: 1 << 26, env: { ...process.env, TZ: 'America/Bogota', LANG: 'es_CO.UTF-8' } }, (error, salida, avisos) => {
    const destino = f.replace(/\.m?js$/, '.txt');
    if (error || avisos) { mal++; console.error(f + ':', (error?.killed ? 'no termina' : avisos || error.message).trim().split('\n').slice(0, 4).join('\n  ')); return ok(); }
    if (!existsSync(destino) || readFileSync(destino, 'utf8') !== salida) { distintos++; ver ? console.log('cambia', destino) : writeFileSync(destino, salida); }
    ok();
  }));
  const cola = [...casos];
  await Promise.all(Array.from({ length: 6 }, async () => { while (cola.length) await uno(cola.shift()); }));
  console.log(`${casos.length} programas, ${distintos} resultados ${ver ? 'cambiarían' : 'escritos'}, ${mal} con problemas`);
  if (mal) process.exitCode = 1;
}
