#!/usr/bin/env node
// Guarda lo que escribe Node con cada programa de crates/js/tests/casos: junto a `x.js` queda `x.txt`.
//
//   node herramientas/js-casos.mjs [carpeta o archivo...]     vuelve a generar los .txt (todos, si no se indica nada)
//   node herramientas/js-casos.mjs --ver [...]                no escribe: enseña qué cambiaría
//
// Los `.js` corren como guiones en el ámbito global (`var` crea propiedades de `globalThis` y no hay `require`) y los `.mjs` como módulos.
// Todos corren en la zona horaria de Bogotá, salvo los que empiezan por `// zona: Europe/Madrid` o la que sea.
// Se ejecutan de uno en uno: son muchos y el equipo tiene que poder usarse mientras tanto.
import { spawnSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import vm from 'node:vm';

const YO = fileURLToPath(import.meta.url), RAIZ = resolve(dirname(YO), '../crates/js/tests/casos');
const args = process.argv.slice(2);

const quejarse = (e) => {
  let texto = '?';
  try { texto = String(e); } catch { /* también falla en Faro */ }
  console.log('sin capturar: ' + texto);
};

// Las trazas tienen también las llamadas de Node y de este guion, que en Faro no existen, y la dirección entera de los módulos.
const limpiar = (texto, carpeta) => {
  const lineas = [];
  for (const linea of texto.replaceAll(pathToFileURL(carpeta).href + '/', '').split('\n')) {
    const ajena = /^\s+at (?:.*\(|async )?(?:node:|file:\S*js-casos\.mjs)[^)]*?:\d+:\d+\)?(.*)$/.exec(linea);
    if (!ajena) lineas.push(linea);
    else if (lineas.length) lineas[lineas.length - 1] += ajena[1];
  }
  return lineas.join('\n');
};

if (args[0] === '--uno') {
  const archivo = resolve(args[1]);
  process.on('unhandledRejection', quejarse);
  process.on('uncaughtException', quejarse);
  if (archivo.endsWith('.mjs')) await import(pathToFileURL(archivo)).catch(quejarse);
  else try { vm.runInThisContext(readFileSync(archivo, 'utf8'), { filename: basename(archivo) }); } catch (e) { quejarse(e); }
} else {
  const ver = args.includes('--ver'), casos = [];
  const buscar = (p) => {
    if (statSync(p).isFile()) casos.push(p);
    else if (existsSync(join(p, 'principal.mjs'))) casos.push(join(p, 'principal.mjs'));
    else for (const n of readdirSync(p).sort()) if (/\.m?js$/.test(n) || !n.includes('.')) buscar(join(p, n));
  };
  const pedidos = args.filter((a) => a !== '--ver');
  for (const p of pedidos.length ? pedidos : [RAIZ]) buscar(resolve(p));
  let distintos = 0, mal = 0;
  for (const caso of casos) {
    const TZ = /^\/\/ zona: (\S+)/.exec(readFileSync(caso, 'utf8'))?.[1] ?? 'America/Bogota';
    const r = spawnSync(process.execPath, ['--no-warnings', '--expose-gc', YO, '--uno', caso], {
      timeout: 20_000, maxBuffer: 1 << 26, encoding: 'utf8', env: { ...process.env, TZ, LANG: 'es_CO.UTF-8' },
    });
    const destino = caso.replace(/\.m?js$/, '.txt');
    if (r.error || r.status || r.stderr) { mal++; console.error(caso + ':', String(r.error ?? r.stderr).trim().split('\n').slice(0, 6).join('\n  ')); }
    else {
      const texto = limpiar(r.stdout, dirname(caso));
      if (existsSync(destino) && readFileSync(destino, 'utf8') === texto) continue;
      distintos++;
      if (ver) console.log('cambia', destino);
      else writeFileSync(destino, texto);
    }
  }
  console.log(`${casos.length} programas, ${distintos} resultados ${ver ? 'cambiarían' : 'escritos'}, ${mal} con problemas`);
  if (mal) process.exitCode = 1;
}
