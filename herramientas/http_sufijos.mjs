// Genera la lista de sufijos públicos de `crates/http` y los casos con los que se prueba.
//
//   node herramientas/http_sufijos.mjs [public_suffix_list.dat[.gz]]
//
// La lista es la de publicsuffix.org (licencia MPL 2.0), en la copia que trae Tcl si se instaló con Homebrew. Las respuestas de los casos son de
// la orden `psl`, de libpsl, leyendo la misma lista.
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { domainToASCII, fileURLToPath } from 'node:url';
import { gunzipSync } from 'node:zlib';

const buscar = () => { const base = '/opt/homebrew/Cellar/tcl-tk';
  for (const v of readdirSync(base)) for (const f of readdirSync(join(base, v, 'lib/tcl9.0'))) if (f.startsWith('cookiejar'))
    return join(base, v, 'lib/tcl9.0', f, 'public_suffix_list.dat.gz');
  throw new Error('no encuentro la lista: indica dónde está'); };
const origen = process.argv[2] ?? buscar();
let lista = readFileSync(origen);
if (origen.endsWith('.gz')) lista = gunzipSync(lista);
const reglas = [];
for (const linea of lista.toString('utf8').split('\n')) {
  const regla = linea.split(/\s/)[0];
  if (!regla || regla.startsWith('//')) continue;
  const marca = /^(\*\.|!)?/.exec(regla)[0];
  const nombre = domainToASCII(regla.slice(marca.length));
  if (!nombre) throw new Error(`no entiendo ${regla}`);
  reglas.push(marca + nombre);
}
const ordenadas = [...new Set(reglas)].sort();
const raiz = fileURLToPath(new URL('../crates/http/', import.meta.url));
writeFileSync(join(raiz, 'src/cookie/suffixes.txt'), `// Lista de sufijos públicos de https://publicsuffix.org/list/, con licencia MPL 2.0 (https://mozilla.org/MPL/2.0/).
// Generado por herramientas/http_sufijos.mjs: sin comentarios, en ASCII y ordenado. No lo cambies a mano.
${ordenadas.join('\n')}\n`);

// Casos: una de cada treinta reglas, y todas las que tienen marca, con cero, una y dos etiquetas delante.
const casos = new Set(['com', 'ejemplo', 'a.ejemplo', 'b.a.ejemplo', 'localhost', 'xn--and-6ma2c.es']);
ordenadas.forEach((r, i) => { if (i % 30 && !/^[*!]/.test(r)) return;
  const n = r.replace(/^(\*\.|!)/, '');
  for (const antes of ['', 'a.', 'b.a.', 'c.b.a.']) casos.add(antes + n); });
const nombres = [...casos], carpeta = mkdtempSync(join(tmpdir(), 'faro-psl-'));
try {
  const archivo = join(carpeta, 'lista.dat');
  writeFileSync(archivo, lista);
  const salida = execFileSync('psl', ['--load-psl-file', archivo, '--print-reg-domain', '--batch'], { input: nombres.join('\n') + '\n', encoding: 'utf8' }).trimEnd().split('\n');
  if (salida.length !== nombres.length) throw new Error(`psl ha contestado ${salida.length} de ${nombres.length}`);
  writeFileSync(join(raiz, 'tests/datos/sufijos.txt'), nombres.map((n, i) => `${n} ${salida[i].split(': ').pop().replace('(null)', '-')}`).join('\n') + '\n');
} finally { rmSync(carpeta, { recursive: true }); }
console.log(`${ordenadas.length} reglas, ${nombres.length} casos`);
