#!/usr/bin/env node
// Programas del banco de crates/js estropeados al azar, que se ejecutan en Node y en Faro para comparar lo que escriben.
//
//   node herramientas/js-mutantes.mjs                                  300 programas
//   node herramientas/js-mutantes.mjs --semilla 7 --programas 1000
//   node herramientas/js-mutantes.mjs --semilla 7 --ver 12             enseña qué se le ha cambiado al programa 12 de esa tanda
//
// Se toma un programa de tests/casos y se le quitan, repiten, cambian y mezclan trozos. Los que en Node acaban pronto, sea bien o mal, se
// guardan en una carpeta temporal con lo que han escrito, y la prueba `casos` los ejecuta como si fueran un banco más. La prueba
// `mutantes`, que no necesita Node, hace cambios parecidos y solo mira que nada se rompa.
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import { format } from 'node:util';
import { setFlagsFromString } from 'node:v8';
import vm from 'node:vm';

// Sin esto, la traza de un `eval` puede citar otro programa en el que ya había salido el mismo texto.
setFlagsFromString('--no-compilation-cache');

const root = join(dirname(fileURLToPath(import.meta.url)), '..'), bank = join(root, 'crates/js/tests/casos');
const option = (name, value) => { const at = process.argv.indexOf('--' + name); return at < 0 ? value : Number(process.argv[at + 1]); };
const seed = option('semilla', 1), shown = option('ver', -1), count = Math.max(option('programas', 300), shown + 1);

/** Generador reproducible (mulberry32). */
const random = seed => { let state = seed >>> 0; return () => { state = (state + 0x6d2b79f5) | 0; let t = Math.imul(state ^ (state >>> 15), 1 | state); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }; };

const WORDS = `null undefined NaN this super new arguments async await yield let const var static of get set in instanceof typeof void delete class extends function return throw break continue with eval 0 1 -1 0.5 (-0) 2147483647 4294967295 (2**53) 1e400 7n '' 'length' '__proto__' 'constructor' '\\ud83d'
  Symbol.iterator Symbol.toPrimitive Symbol.species Symbol.toStringTag Object Array Function Proxy Reflect Promise Map Set WeakMap String BigInt Error JSON Math Iterator Object.prototype Array.prototype {} [] [1,,2] {__proto__:null} (()=>{}) (()=>5) function*(){yield/**/1} class{#p;static/**/x=1} new.target Infinity true false`.split(/\s+/).map(word => word.replaceAll('/**/', ' '));
const SIGNS = '= == === != => ... ?. ?? ??= && || &&= + - * % ** **= += << >> >>> >>>= & | ^ < > <= >= ! ~ ++ -- , ; : ? . ( ) [ ] { }'.split(' ');
const TOKEN = /[\w$\u0080-\uffff]+|\s+|'(?:[^'\\\n]|\\.)*'|"(?:[^"\\\n]|\\.)*"|\/\/.*|>>>=|\.\.\.|===|!==|\*\*=|<<=|>>=|>>>|&&=|\|\|=|\?\?=|=>|==|!=|<=|>=|&&|\|\||\?\?|\?\.|\+\+|--|\+=|-=|\*=|\/=|%=|&=|\|=|\^=|<<|>>|\*\*|\$\{|[^]/g;
const isSign = token => /^[!-/:-@[-^{-~]/.test(token) && !/^['"$]/.test(token);

function mutate(source, next) {
  const below = n => Math.floor(next() * n), pick = list => list[below(list.length)], parts = source.match(TOKEN) ?? [];
  for (let i = 1 + below(3); i > 0 && parts.length > 1; i--) {
    const at = below(parts.length), other = below(parts.length), length = 1 + below(next() < 0.7 ? 4 : 30), kind = below(10);
    if (kind === 0) parts.splice(at, length);
    else if (kind === 1) parts.splice(other, 0, ...parts.slice(at, at + length));
    else if (kind === 2) [parts[at], parts[other]] = [parts[other], parts[at]];
    // Cambiar una cosa por otra de su clase suele dar un programa correcto.
    else if (kind < 7) { const same = parts.filter(token => token.trim() && isSign(token) === isSign(parts[at])); if (same.length && parts[at].trim()) parts[at] = pick(same); }
    else parts[at] = pick(isSign(parts[at]) ? SIGNS : WORDS);
  }
  return parts.join('');
}

const find = folder => readdirSync(folder, { withFileTypes: true }).flatMap(entry => (entry.isDirectory() ? find(join(folder, entry.name)) : /\.js$/.test(entry.name) ? [join(folder, entry.name)] : []));
// Las llamadas de Node y de este guion, que en Faro no existen.
const FOREIGN = /^\s+at (?:.*\(|async )?(?:node:|file:\S*js-mutantes\.mjs)[^)]*?:\d+:\d+\)?(.*)$/;
const clean = text => { const lines = []; for (const line of text.split('\n')) { const foreign = FOREIGN.exec(line); if (!foreign) lines.push(line); else if (lines.length) lines[lines.length - 1] += foreign[1]; } return lines.join('\n'); };

let lines = [];
const complain = error => { let text = '?'; try { text = String(error); } catch { /* también falla en Faro */ } lines.push('sin capturar: ' + text); };
process.on('unhandledRejection', complain);

/** `queueMicrotask`, que en un contexto nuevo no está. */
const QUEUE = `complain => {
  const done = Promise.resolve(), { then } = Promise.prototype, { apply } = Reflect;
  globalThis.queueMicrotask = f => {
    if (typeof f !== 'function') throw new TypeError("Failed to execute 'queueMicrotask' on 'Window': parameter 1 is not of type 'Function'.");
    apply(then, done, [() => { try { f(); } catch (error) { complain(error); } }]);
  };
}`;

/** Lo que escribe un programa, o nada si no acaba pronto. */
async function record(source, filename) {
  lines = [];
  const tasks = [], log = (...args) => { lines.push(format(...args)); if (lines.length > 3000) throw new Error('demasiado'); };
  // Un objeto global de verdad: el que hace Node con uno que se le dé tiene otros atributos.
  const context = vm.createContext(vm.constants.DONT_CONTEXTIFY, { microtaskMode: 'afterEvaluate' });
  Object.assign(context, { console: Object.fromEntries(['log', 'info', 'debug', 'warn', 'error'].map(name => [name, { [name](...args) { log(...args); } }[name]])), setImmediate: f => { tasks.push(f); }, gc: () => {} });
  vm.runInContext(QUEUE, context)(complain);
  const run = script => {
    try { script.runInContext(context, { timeout: 400 }); } catch (error) {
      if (error?.code === 'ERR_SCRIPT_EXECUTION_TIMEOUT') throw error;
      complain(error);
      // Si falla, no vacía la cola de microtareas.
      run(new vm.Script('0'));
    }
  };
  try {
    let script;
    try { script = new vm.Script(source, { filename }); } catch (error) { complain(error); return lines.join('\n') + '\n'; }
    run(script);
    await new Promise(setImmediate);
    for (let task, turns = 0; (task = tasks.shift()); await new Promise(setImmediate)) { if (++turns > 1000) return null; context.__task = task; run(new vm.Script('{ const task = __task; delete globalThis.__task; task(); }')); }
    return clean(lines.join('\n') + (lines.length ? '\n' : ''));
  } catch { return null; }
}

// Los que lo piden todo tardarían demasiado, y no hay forma de comparar cuándo pasa cada recolección. Tampoco valen los que en un contexto de
// Node no hacen lo mismo que sueltos, casi siempre porque enseñan un error que para `util.inspect` es de otro mundo.
const programs = [];
for (const path of find(bank).sort()) {
  if (/\/(limites|recoleccion|expresiones-regulares)\/|rellenar-y-repetir/.test(path)) continue;
  if ((await record(readFileSync(path, 'utf8'), basename(path))) === readFileSync(path.replace(/js$/, 'txt'), 'utf8')) programs.push(path);
}

const mutants = Array.from({ length: count }, (_, i) => { const next = random(seed * 100003 + i), path = programs[Math.floor(next() * programs.length)]; return { path, source: mutate(readFileSync(path, 'utf8'), next) }; });
const folder = realpathSync(mkdtempSync(join(tmpdir(), 'faro-js-mutantes-')));
try {
  if (shown >= 0) {
    const { path, source } = mutants[shown];
    writeFileSync(join(folder, 'mutante.js'), source);
    console.log(relative(root, path) + '\n' + spawnSync('diff', [path, join(folder, 'mutante.js')], { encoding: 'utf8' }).stdout);
  } else {
    let kept = 0;
    for (const [index, { source }] of mutants.entries()) {
      const name = String(index).padStart(5, '0'), expected = await record(source, `${name}.js`);
      if (expected === null || /RegExp|Regular expression|regular expression/.test(expected)) continue;
      kept++;
      writeFileSync(join(folder, `${name}.js`), source);
      writeFileSync(join(folder, `${name}.txt`), expected);
    }
    const { stdout, stderr } = spawnSync('cargo', ['test', '-q', '-p', 'faro-js', '--test', 'casos', 'los_programas'], { cwd: root, encoding: 'utf8', maxBuffer: 1 << 28, env: { ...process.env, BANCO: folder } });
    const failures = (stdout + stderr).split('\n').filter(line => /^\d{5}\.js|^  l|^    (esperado|obtenido)|^thread .*(overflow|panicked)|fatal/.test(line));
    const different = failures.filter(line => /^\d{5}\.js/.test(line)).length;
    console.log(failures.join('\n'));
    console.log(`semilla ${seed}: ${kept - different} de ${kept} iguales, a partir de ${programs.length} programas; ${count - kept} no acaban a tiempo en Node`);
  }
} finally {
  rmSync(folder, { recursive: true });
}
