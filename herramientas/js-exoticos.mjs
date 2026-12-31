#!/usr/bin/env node
// Genera `crates/js/tests/anfitrion/exoticos.txt`: lo que dan en Chromium los objetos con acceso por índice y por nombre.
//
//   node herramientas/js-exoticos.mjs
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url)), folder = join(here, '../crates/js/tests/anfitrion');
const program = `(() => { sessionStorage.clear();
  const list = document.querySelectorAll('p'), map = document.querySelector('div').dataset, coll = document.getElementsByTagName('p'), store = sessionStorage;
  return eval(${JSON.stringify(readFileSync(join(folder, 'exoticos.js'), 'utf8'))}); })()`;
// En un archivo, porque una página sin dirección no tiene `sessionStorage`.
const temporary = mkdtempSync(join(tmpdir(), 'faro-js-')), page = join(temporary, 'pagina.html');
writeFileSync(page, '<!doctype html><body><p id=first></p><p id=second></p><p id=item></p><div data-a=1 data-b-c=2 data-to-string=x></div>');
const { stdout, stderr, status } = spawnSync(process.execPath, [join(here, 'oraculo.mjs'), 'evaluar', page, program], { encoding: 'utf8' });
rmSync(temporary, { recursive: true });
if (status !== 0) throw new Error(stderr.slice(0, 500));
const text = stdout.trim().startsWith('"') ? JSON.parse(stdout) : stdout.trimEnd();
writeFileSync(join(folder, 'exoticos.txt'), text + '\n');
console.log(`${text.split('\n').length} resultados`);
