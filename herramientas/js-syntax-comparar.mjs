// Compara `js-syntax` con V8 (veredictos y mensajes) y con acorn (árboles), a lo grande.
//
//   alias comparar='node --expose-internals --experimental-vm-modules --no-warnings \
//     --max-semi-space-size=8 --max-old-space-size=320 herramientas/js-syntax-comparar.mjs'
//   comparar programa s 'a => b'              un programa, con todo detalle
//   comparar archivos CARPETA [PARTE TOTAL]   todos los .js, .mjs y .cjs de una carpeta, como guion y como módulo
//   comparar azar SEMILLA CUANTOS             programas al azar: un tercio de la gramática de `js-syntax-azar.mjs`, un
//                                             tercio de mutaciones de esos y un tercio de mutaciones de los fragmentos
//
// Acaba con error si algún veredicto o algún árbol no coincide.
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { azar, generar, mutar } from './js-syntax-azar.mjs';
import { analizar, volcar } from './js-syntax-estree.mjs';
import { arbolesFaro, fragmentos, veredictosFaro, veredictoV8 } from './js-syntax-oraculo.mjs';

const cuenta = { veredictos: 0, validos: 0, veredicto: 0, mensaje: 0, sitio: 0, arboles: 0, arbol: 0, bytes: 0 };
const enTexto = (v) => (v ? `${v.linea}:${v.columna} ${v.mensaje}` : 'ok');

/** Discrepancias conocidas en las que tenemos razón, o que no son cosa de este analizador. */
function esConocida(v8, faro, fuente) {
  // El patrón de una expresión regular lo comprueba quien la compila.
  if (v8 && /^Invalid regular expression: \/.*: /s.test(v8.mensaje)) return true;
  // En un campo estático, V8 reserva `await` como si fuera un bloque `static`, salvo que haya delante un campo de instancia.
  if (v8 && v8.mensaje === 'Unexpected reserved word' && /\bstatic\b[^]*=[^]*\bawait\b/.test(fuente)) return true;
  if (v8) return false;
  // V8 acepta `return` y `await` en un bloque `static` que sigue a un campo, `super()++` y `new import(a).b`. La norma no.
  return ['Illegal return statement', 'Unexpected reserved word'].includes(faro.mensaje) && /static\s*{/.test(fuente)
    || /^Invalid left-hand side/.test(faro.mensaje) && /super\s*\(/.test(fuente)
    || faro.mensaje === 'Cannot use new with import'
    // Es posterior a ECMAScript 2024.
    || /\busing\b|\bimport\s*(\.\s*)?(source|defer)\b/.test(fuente);
}

/** Compara unos programas `[objetivo, fuente, nombre]`. Con `detalle` cuenta también las diferencias de mensaje. */
async function comparar(programas, detalle) {
  const veredictos = await veredictosFaro(programas);
  const validos = [];
  programas.forEach(([objetivo, fuente, nombre], i) => {
    const v8 = veredictoV8(objetivo, fuente), faro = veredictos[i];
    cuenta.veredictos++;
    if (!faro) validos.push(programas[i]);
    if (!v8) cuenta.validos++;
    if (!v8 !== !faro) {
      if (esConocida(v8, faro, fuente)) return;
      cuenta.veredicto++;
      console.log(`VEREDICTO ${objetivo} ${nombre ?? JSON.stringify(fuente)}\n    V8:   ${enTexto(v8)}\n    Faro: ${enTexto(faro)}`);
    } else if (v8 && v8.mensaje !== faro.mensaje) {
      cuenta.mensaje++;
      if (detalle) console.log(`MENSAJE ${objetivo} ${nombre ?? JSON.stringify(fuente)}\n    V8:   ${enTexto(v8)}\n    Faro: ${enTexto(faro)}`);
    } else if (v8 && v8.linea && enTexto(v8) !== enTexto(faro)) {
      cuenta.sitio++;
    }
  });
  const arboles = await arbolesFaro(validos);
  validos.forEach(([objetivo, fuente, nombre], i) => {
    let suyo;
    try { suyo = analizar(objetivo, fuente); } catch { return; }
    cuenta.arboles++;
    cuenta.bytes += fuente.length;
    const esperado = Buffer.from(volcar(suyo, objetivo, fuente)), nuestro = arboles[i];
    // Para decidir si `let` empieza una declaración, acorn mira lo que sigue sin saltarse los comentarios de HTML.
    if (esperado.equals(nuestro) || objetivo !== 'm' && /\blet\s*(<!--|.*\n\s*-->)/.test(fuente)) return;
    cuenta.arbol++;
    let k = 0;
    while (esperado[k] === nuestro[k]) k++;
    const trozo = (t) => t.toString('utf8', Math.max(0, k - 200), k + 150);
    console.log(`ÁRBOL ${objetivo} ${nombre ?? JSON.stringify(fuente)}\n    acorn: …${trozo(esperado)}\n    Faro:  …${trozo(nuestro)}`);
  });
}

function* archivos(carpeta) {
  for (const entrada of readdirSync(carpeta, { withFileTypes: true })) {
    const ruta = join(carpeta, entrada.name);
    if (entrada.isDirectory()) yield* archivos(ruta);
    else if (entrada.isFile() && /\.[cm]?js$/.test(entrada.name)) yield ruta;
  }
}

const [orden, ...resto] = process.argv.slice(2);
if (orden === 'programa') {
  await comparar([[resto[0], resto[1]]], true);
  console.log(`V8: ${enTexto(veredictoV8(...resto))}\n${(await arbolesFaro([resto]))[0]}`);
} else if (orden === 'archivos') {
  const [carpeta, parte = 0, total = 1] = resto;
  const rutas = [...archivos(carpeta)].sort().filter((_, i) => i % total === +parte);
  // En lotes, para no tener en memoria todos los árboles a la vez: cada uno ocupa decenas de veces lo que su fuente.
  let lote = [], tamano = 0;
  for (const ruta of rutas) {
    const fuente = readFileSync(ruta, 'utf8');
    for (const objetivo of 'sm') {
      lote.push([objetivo, fuente, ruta]);
      tamano += fuente.length;
      if (tamano < 1e6) continue;
      await comparar(lote);
      [lote, tamano] = [[], 0];
    }
  }
  await comparar(lote);
} else if (orden === 'azar') {
  const r = azar(+resto[0]);
  const escritos = fragmentos();
  for (let quedan = +resto[1]; quedan > 0; quedan -= 5000) {
    const programas = Array.from({ length: Math.min(quedan, 5000) }, (_, i) => {
      const [objetivos, fragmento] = r.uno(escritos);
      const objetivo = r.uno(i % 3 === 2 ? objetivos : 'sssem');
      const programa = i % 3 === 2 ? fragmento : generar(r, objetivo === 'm' ? 'modulo' : 'programa', 1 + r.menor(5));
      return [objetivo, (i % 3 === 0 ? programa : mutar(r, programa)).slice(0, 5000).toWellFormed()];
    });
    await comparar(programas);
  }
} else {
  console.error('uso: comparar programa OBJETIVO TEXTO | archivos CARPETA [PARTE TOTAL] | azar SEMILLA CUANTOS');
  process.exit(2);
}
const c = cuenta;
console.log(`${c.veredictos} veredictos (${c.validos} de programas válidos): ${c.veredicto} distintos; de los errores, ` +
  `${c.mensaje} con otro mensaje y ${c.sitio} en otro sitio`);
console.log(`${c.arboles} árboles (${(c.bytes / 1e6).toFixed(1)} MB de fuente): ${c.arbol} distintos`);
process.exit(c.veredicto || c.arbol ? 1 : 0);
