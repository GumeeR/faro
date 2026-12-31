// Escribe `crates/js-syntax/tests/datos/veredictos.txt`: qué dice V8 de miles de programas cortos, y qué árbol les da acorn.
//
//   node --expose-internals --experimental-vm-modules --no-warnings herramientas/js-syntax-veredictos.mjs
//
// Los programas salen de cuatro sitios: los escritos a mano en `fragmentos.txt`; cada palabra con algo de especial en cada
// sitio donde puede ir un nombre; cada pareja de declaraciones del mismo nombre en cada clase de ámbito; y al azar.
//
// Formato: OBJETIVOS ⇥ VEREDICTO ⇥ PROGRAMA. El veredicto es `línea:columna mensaje`, o bien `ok` y, por cada objetivo, un
// resumen de 32 bits de su árbol (o `-` si acorn no lo acepta). En el programa, ⏎ es un salto de línea y ⟦X⟧ el carácter de
// código X en hexadecimal.
import { writeFileSync } from 'node:fs';
import { azar, generar, mutar } from './js-syntax-azar.mjs';
import { analizar, volcar } from './js-syntax-estree.mjs';
import { abrir, DATOS, fragmentos, veredictoV8 } from './js-syntax-oraculo.mjs';

// Se escribe con su código todo lo que no se vería o confundiría a quien lea el archivo.
const cerrar = (texto) => texto.replace(/\n/g, '⏎')
  .replace(/[\p{C}\p{Z}\u{1d4b3}]/gu, (c) => (c === ' ' ? c : `⟦${c.codePointAt(0).toString(16)}⟧`));

const PALABRAS = ['a', 'await', 'yield', 'let', 'static', 'async', 'of', 'get', 'eval', 'arguments', 'enum', 'interface', 'if',
  'this', 'null', 'constructor', 'l\\u0065t', 'yi\\u0065ld', '\\u0061wait', 'st\\u0061tic', 'cl\\u0061ss', '#a', '1', '"a"'];

const SITIOS = ['@', '@ = 1', '@++', '[@] = 1', '({@} = 1)', '({@})', '({a: @} = 1)', '({@: 1})', '({@ = 1} = 1)', 'a.@', 'a?.@', 'var @',
  'let @', 'const @ = 1', 'var [@] = 1', 'let {@} = 1', 'let {a: @} = 1', 'let {@: a} = 1', 'let [...@] = 1', 'function @() {}',
  '(function @() {})', 'function* @() {}', '(function* @() {})', 'async function @() {}', '(async function @() {})', 'class @ {}',
  '(class @ {})', 'class A extends @ {}', 'function f(@) {}', 'function f(@) { "use strict" }', 'function f([@]) {}',
  'function f(...@) {}', 'function f(a = @) {}', '(@) => 1', '@ => 1', 'async (@) => 1', 'async @ => 1', '(a = @) => 1',
  '([@]) => 1', '({@}) => 1', '(...@) => 1', '@: 1', '@: while (1) break @', 'try {} catch (@) {}', 'try {} catch ([@]) {}',
  'for (@ of a) ;', 'for (@ in a) ;', 'for (@; ; ) ;', 'for (var @ of a) ;', 'for (let @ of a) ;', 'for (let @; ; ) ;',
  'for (const @ in a) ;', '({ @() {} })', '({ get @() {} })', '({ async @() {} })', '({ *@() {} })', 'class A { @ }',
  'class A { @ = 1 }', 'class A { @() {} }', 'class A { static @ }', 'class A { static @() {} }', 'class A { get @() {} }',
  'class A { async @() {} }', 'class A { *@() {} }', 'class A { static async *@() {} }', 'class A { a = @ }',
  'class A { static { @ } }', 'class A { static { var @ } }', 'class A { static { (@) => 1 } }', 'function* g() { @ }',
  'function* g() { var @ }', 'function* g(@) {}', 'function* g() { (@) => 1 }', 'async function f() { @ }',
  'async function f() { var @ }', 'async function f(@) {}', 'async function f() { (@) => 1 }', '() => { @ }', '"use strict"; @',
  'if (1) @', 'if (1) function @() {}', 'do @; while (1)', 'new @', 'typeof @', 'delete @', '@ a', '@⏎a', '@ [a] = 1', '@ (a)',
  '@ {}', '`${@}`', 'import(@)', 'new.@'];
const SITIOS_DE_MODULO = ['import @ from "m"', 'import {@} from "m"', 'import {@ as a} from "m"', 'import {a as @} from "m"',
  'import * as @ from "m"', 'export {@}', 'export {@ as a}', 'export {a as @}; var a', 'export {@} from "m"', 'export * as @ from "m"',
  'export var @', 'export let @', 'export function @() {}', 'export class @ {}', 'export default @', 'import a from "m" with {@: "a"}'];

const DECLARACIONES = ['let a;', 'const a = 1;', 'class a {}', 'function a() {}', 'function* a() {}', 'async function a() {}', 'var a;',
  '{ var a }', '{ function a() {} }', '{ let a }', 'for (var a; ; ) ;', 'for (let a; ; ) ;', 'if (1) function a() {}', 'a: function a() {}',
  '{ { var a } }', 'try {} catch (a) { var a }', '() => { var a };'];
const AMBITOS = ['@', '{ @ }', 'function f() { @ }', '() => { @ }', 'function f(a) { @ }', '(function a() { @ })', 'switch (1) { case 1: @ }',
  'for (let a; ; ) { @ }', 'for (var a of b) { @ }', 'try {} catch (a) { @ }', 'try {} catch ([a]) { @ }', 'class A { static { @ } }'];
const AMBITOS_PARTIDOS = ['switch (1) { case 1: @ default: @ }', 'try { @ } finally { @ }', 'if (1) { @ } else { @ }'];

const lineas = ['# Lo escribe herramientas/js-syntax-veredictos.mjs a partir de V8 ' + process.versions.v8 + '. No lo cambies a mano.'];
let programas = 0;

/** Añade un programa. Los objetivos con el mismo veredicto van en la misma línea. */
function anadir(objetivos, programa) {
  const grupos = new Map();
  for (const objetivo of objetivos) {
    const v = veredictoV8(objetivo, programa);
    // El patrón de una expresión regular no lo comprueba el analizador, sino quien la compila.
    if (v && /^Invalid regular expression: \/.*: /s.test(v.mensaje)) continue;
    const veredicto = v ? `${v.linea}:${v.columna} ${v.mensaje}` : 'ok';
    grupos.set(veredicto, (grupos.get(veredicto) ?? '') + objetivo);
    programas++;
  }
  for (const [veredicto, juntos] of grupos) {
    const arboles = veredicto === 'ok' ? [...juntos].map((objetivo) => ' ' + resumen(objetivo, programa)).join('') : '';
    lineas.push(`${juntos}\t${cerrar(veredicto)}${arboles}\t${cerrar(programa)}`);
  }
}

/** FNV-1a de 32 bits del árbol de acorn. */
function resumen(objetivo, programa) {
  let arbol;
  try { arbol = analizar(objetivo, programa); } catch { return '-'; }
  let h = 0x811c9dc5;
  for (const byte of Buffer.from(volcar(arbol, objetivo, programa))) h = Math.imul(h ^ byte, 0x01000193);
  return (h >>> 0).toString(16).padStart(8, '0');
}

lineas.push('', '## Escritos a mano');
for (const [objetivos, programa] of fragmentos()) anadir(objetivos, programa);

lineas.push('', '## Cada palabra en cada sitio');
for (const sitio of SITIOS) for (const palabra of PALABRAS) anadir('sem', abrir(sitio.replaceAll('@', () => palabra)));
for (const sitio of SITIOS_DE_MODULO) for (const palabra of PALABRAS) anadir('m', sitio.replaceAll('@', () => palabra));

lineas.push('', '## Cada pareja de declaraciones en cada ámbito');
for (const una of DECLARACIONES) {
  for (const otra of DECLARACIONES) for (const ambito of AMBITOS) anadir('sem', ambito.replace('@', `${una} ${otra}`));
  for (const otra of DECLARACIONES) for (const ambito of AMBITOS_PARTIDOS) anadir('sem', ambito.replace('@', una).replace('@', otra));
}

lineas.push('', '## Al azar');
const r = azar(20241227);
for (let i = 0; i < 2400; i++) {
  const objetivo = r.uno(['s', 's', 's', 'e', 'm']);
  let programa = generar(r, objetivo === 'm' ? 'modulo' : 'programa', 1 + r.menor(4));
  if (i % 2) programa = mutar(r, programa);
  // Los largos tienen varios errores a la vez y no enseñan nada que no esté en los cortos.
  if (programa.length < 160) anadir(objetivo, programa.toWellFormed());
}

writeFileSync(DATOS + 'veredictos.txt', lineas.join('\n') + '\n');
console.log(`${programas} veredictos en ${lineas.length} líneas`);
process.exit(0);
