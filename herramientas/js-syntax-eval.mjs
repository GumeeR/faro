// Escribe `crates/js-syntax/tests/datos/eval.txt`: qué dice V8 del código de un `eval` directo según desde dónde se llame, y
// de los textos que se le pasan a `Function` y a sus variantes.
//
//   node --no-warnings herramientas/js-syntax-eval.mjs
//
// Aquí no basta con compilar: hay que llamar de verdad a `eval` en cada sitio. Lo que falle al ejecutarse no cuenta, y para
// distinguirlo de un error temprano se mira si es un `SyntaxError`.
//
// Formato: SITIO ⇥ VEREDICTO ⇥ CÓDIGO, con el código entre PARÁMETROS ¦ CUERPO para las funciones. ⏎ es un salto de línea.
import { writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';

const DESTINO = fileURLToPath(new URL('../crates/js-syntax/tests/datos/eval.txt', import.meta.url));
const llamada = 'try { eval(codigo) } catch (error) { fallo(error) }';

// La prueba de Rust sabe con qué opciones corresponde cada sitio.
const SITIOS = {
  guion: llamada,
  estricto: `"use strict"; ${llamada}`,
  funcion: `(function () { ${llamada} })()`,
  flecha: `(() => { ${llamada} })()`,
  'flecha-en-funcion': `(function () { (() => { ${llamada} })() })()`,
  metodo: `({ m() { ${llamada} } }).m()`,
  'funcion-en-metodo': `({ m() { (function () { ${llamada} })() } }).m()`,
  'flecha-en-metodo': `({ m() { (() => { ${llamada} })() } }).m()`,
  constructor: `new class { constructor() { ${llamada} } }`,
  'constructor-derivado': `try { new class extends Object { constructor() { ${llamada} } } } catch {}`,
  'flecha-en-derivado': `try { new class extends Object { constructor() { (() => { ${llamada} })() } } } catch {}`,
  campo: `try { new class { #a; b = eval(codigo) } } catch (error) { fallo(error) }`,
  'metodo-con-privado': `new class { #a; m() { ${llamada} } }().m()`,
  'clase-dentro-de-otra': `new class { #a; m() { new class { #c; m() { ${llamada} } }().m() } }().m()`,
  'bloque-estatico': `(class { static #a; static { ${llamada} } })`,
};

const CODIGOS = ['1', 'super.x', 'super["x"]', 'super()', 'new.target', 'arguments', 'this.#a', 'this.#b', '#a in this', '#b in this',
  'delete this.#a', '() => super.x', '() => super()', '() => new.target', '() => arguments', '() => this.#a', '() => { () => super.x }',
  'function f() { super.x }', 'function f() { super() }', 'function f() { new.target }', 'function f() { arguments }',
  'function f() { this.#a }', '({ m() { super.x } })', '({ m() { super() } })', '({ [super.x]: 1 })', '(a = super.x) => 1',
  '(a = new.target) => 1', 'var arguments', 'let arguments', '(arguments) => 1', 'arguments => 1', '({ arguments })', '({ arguments: 1 })',
  'a.arguments', 'arguments: 1', 'function f(arguments) {}', 'function arguments() {}', '(class { a = arguments })',
  '(class { [arguments] = 1 })', '(class { [super.x] = 1 })', '(class { a = super.x })', '(class extends Object { constructor() { super() } })',
  '(class { constructor() { super() } })', '(class { m() { super.x } })', '(class { #d; m() { this.#a; this.#d } })', '(class { #a; m() { this.#a } })',
  '(class { m() { this.#e } })', '(class extends (super.x) {})', '(class { static { super.x } })', '(class { static { arguments } })',
  'let a; let a', 'let a; var a', 'var a; var a', 'with ({}) ;', '010', '"\\01"', 'delete arguments', 'yield', 'yield 1', 'var yield',
  'await', 'await 1', 'var await', 'async () => await 1', 'return', 'break', 'continue', 'import.meta', 'import a from "b"', 'export {}',
  'eval = 1', 'interface', 'var let', 'let⏎a', '"use strict"; 010', '"use strict"; arguments = 1', '#!a', '<!-- a', '--> a', '',
  'function f(a, a) {}', '{ function f() {} function f() {} }', 'if (1) function f() {}', '`${super.x}`', '[super.x] = [1]', 'super.x = 1',
  'super.x++', 'super', 'super.x`a`', 'new super.x', 'typeof super.x', 'super?.x', 'class arguments {}', 'try {} catch (arguments) {}'];

const FUNCIONES = {
  Function,
  GeneratorFunction: function* () {}.constructor,
  AsyncFunction: async function () {}.constructor,
  AsyncGeneratorFunction: async function* () {}.constructor,
};

const TEXTOS = [' ¦ ', 'a, b ¦ return a + b', '/* ¦ */){', '/* ¦ */ return 1', 'a /* ¦ */ return a', 'a // ¦ return a', 'a /**/ ¦ return a',
  'a ¦ }); (function () {', 'a ¦ }) + (function () {', 'a) { } function g( ¦ ', 'a) {}, function ( ¦ ', 'a){}// ¦ ', ') { // ¦ ', ' ¦ }//', ' ¦ } //', ' ¦ }, {',
  'a ¦ }', 'a ¦ {', 'a ¦ {}', 'a ¦ /*', 'a ¦ //', 'a ¦ */', 'a ¦ `', 'a ¦ "', 'a = 1 ¦ "use strict"', 'a = 1 ¦ return a', 'a, a ¦ ',
  'a, a ¦ "use strict"', '...a ¦ ', '...a, b ¦ ', '...a = 1 ¦ ', 'a, ¦ ', ', ¦ ', 'a, , b ¦ ', 'a b ¦ ', 'a; b ¦ ', '1 ¦ ', '"use strict" ¦ ',
  '{a} ¦ return a', '{a} ¦ let a', 'a ¦ let a', 'a ¦ var a', 'a ¦ { let a }', '[a, ...b] ¦ ', '<!-- ¦ ', 'a <!-- ¦ ', 'a⏎--> ¦ ', '--> ¦ ',
  'a ¦ <!-- b', 'a ¦ --> b', 'a ¦ b⏎--> c', '#!a ¦ ', ' ¦ #!a', ' ¦ super.a', ' ¦ super()', 'a = super.b ¦ ', ' ¦ new.target', 'a = new.target ¦ ',
  ' ¦ arguments', 'arguments ¦ ', 'eval ¦ ', 'eval ¦ "use strict"', 'interface ¦ "use strict"', 'yield ¦ ', 'await ¦ ', ' ¦ yield', ' ¦ yield 1', ' ¦ await',
  ' ¦ await 1', ' ¦ var yield', ' ¦ var await', 'a = yield ¦ ', 'a = await 1 ¦ ', 'a = () => await 1 ¦ ', ' ¦ return', ' ¦ return 1', ' ¦ break',
  ' ¦ let a; let a', ' ¦ let a; var a', ' ¦ import.meta', ' ¦ import("a")', ' ¦ this.#a', 'this ¦ ', ' ¦ "use strict"; with (a) b', ' ¦ with (a) b',
  ' ¦ "use strict"; 010', ' ¦ 010', ' ¦ /a/.test(b)', 'a = " ¦ "', 'a = ` ¦ `', 'a = ¦ 1', 'a = 1 / ¦ / 2', 'a = / ¦ /', 'a = /b/ ¦ ', 'a = (b ¦ ', 'a = {b ¦ }',
  'a = function () {} ¦ ', 'a = function () { ¦ }', '(a) ¦ ', 'a.b ¦ ', 'async ¦ ', 'let ¦ ', 'a⏎ ¦ ⏎', 'a ¦ a b', 'a ¦ a⏎b', ' ¦ function anonymous() {}',
  ' ¦ let anonymous', 'anonymous ¦ '];

const abrir = (texto) => texto.replace(/⏎/g, '\n');
const lineas = [`# Lo escribe herramientas/js-syntax-eval.mjs a partir de V8 ${process.versions.v8}. No lo cambies a mano.`];
const anotar = (sitio, error, codigo) => {
  const veredicto = error?.name === 'SyntaxError' ? error.message : 'ok';
  lineas.push(`${sitio}\t${veredicto}\t${codigo}`);
};

for (const [sitio, programa] of Object.entries(SITIOS)) {
  lineas.push('');
  for (const codigo of CODIGOS) {
    // Cada caso en su propio mundo, para que las variables de uno no estorben a otro.
    let error = null;
    const mundo = vm.createContext({ codigo: abrir(codigo), fallo: (e) => { error ??= e; } });
    vm.runInContext(programa, mundo, { timeout: 1000 });
    anotar(sitio, error, codigo);
  }
}
for (const [nombre, crear] of Object.entries(FUNCIONES)) {
  lineas.push('');
  for (const texto of TEXTOS) {
    const [parametros, cuerpo] = abrir(texto).split(' ¦ ');
    let error = null;
    try { crear(parametros, cuerpo); } catch (e) { error = e; }
    anotar(nombre, error, texto);
  }
}
writeFileSync(DESTINO, lineas.join('\n') + '\n');
console.log(`${lineas.filter((l) => l.includes('\t')).length} casos`);
