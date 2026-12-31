// Cuánto tarda cada programa de esta carpeta en Faro y en Node.
//   node herramientas/velocidad/medir.mjs [--veces=3] [--solo=fib,criba] nombre=orden…
// Cada orden recibe detrás el archivo. Sin ninguna: el ejemplo `faro-js`, Node, y Node sin generar código máquina.
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const here = import.meta.dirname, args = process.argv.slice(2);
const option = (name) => args.find((a) => a.startsWith(`--${name}=`))?.split('=')[1];
const times = Number(option('veces') ?? 3), only = option('solo')?.split(',');
const target = process.env.CARGO_TARGET_DIR ?? join(here, '../../target');
let engines = args.filter((a) => !a.startsWith('--')).map((a) => [a.slice(0, a.indexOf('=')), a.slice(a.indexOf('=') + 1).split(' ')]);
if (!engines.length) engines = [['Faro', [join(target, 'release/examples/faro-js')]], ['Node', ['node']], ['sin JIT', ['node', '--jitless']]];

const dir = mkdtempSync(join(tmpdir(), 'velocidad-')), sums = engines.map(() => 0);
const names = readdirSync(here).filter((f) => f.endsWith('.js')).map((f) => f.slice(0, -3)).filter((n) => !only || only.includes(n));
console.log('programa'.padEnd(12) + engines.map(([n]) => n.padStart(10)).join('') + (engines.length > 1 ? '   veces' : ''));
for (const name of names) {
  const file = join(dir, name + '.js'), row = [], results = new Set();
  writeFileSync(file, `const T0 = performance.now(), fin = (r) => console.log(r + ' ' + (performance.now() - T0));\n` + readFileSync(join(here, name + '.js'), 'utf8'));
  for (const [, [program, ...rest]] of engines) {
    let best = Infinity;
    for (let i = 0; i < times; i++) {
      const [result, time] = execFileSync(program, [...rest, file], { encoding: 'utf8' }).trim().split(' ');
      results.add(result); best = Math.min(best, Number(time));
    }
    row.push(best);
  }
  row.forEach((t, i) => { sums[i] += Math.log(t); });
  console.log(name.padEnd(12) + row.map((t) => t.toFixed(1).padStart(10)).join('') + (row.length > 1 ? (row[0] / row[1]).toFixed(1).padStart(8) : '') + (results.size > 1 ? `   ¡dan distinto! ${[...results].join(' / ')}` : ''));
}
const means = sums.map((s) => Math.exp(s / names.length));
console.log('media'.padEnd(12) + means.map((t) => t.toFixed(1).padStart(10)).join('') + (means.length > 1 ? (means[0] / means[1]).toFixed(1).padStart(8) : ''));
rmSync(dir, { recursive: true });
