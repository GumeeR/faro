// Programas al azar para comparar el veredicto del analizador con el de V8.
//
// Una gramática que desarrolla cada símbolo sin mirar dónde está: salen programas con aspecto de JavaScript y llenos de
// errores tempranos, que es lo que se busca. Y mutaciones: a un programa se le quita, repite, cambia o añade algún símbolo.

/** Generador reproducible (mulberry32). */
export function azar(semilla) {
  let a = semilla >>> 0;
  const real = () => { a = (a + 0x6d2b79f5) | 0; let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
  const menor = (n) => Math.floor(real() * n);
  return { real, menor, uno: (lista) => lista[menor(lista.length)] };
}

// Cada símbolo tiene sus desarrollos; los del segundo grupo no crecen y son los que quedan al llegar al fondo.
const G = {
  nombre: [[], ['a', 'a', 'a', 'b', 'b', 'c', 'x', 'async', 'await', 'yield', 'let', 'static', 'get', 'set', 'of', 'eval', 'arguments',
    'constructor', 'target', 'from', 'as', 'interface', 'l\\u0065t', '\\u0061', 'aw\\u0061it', 'accessor', 'undefined']],
  numero: [[], ['0', '1', '1.5', '.5', '1e3', '0x1f', '0b11', '0o17', '017', '08', '1_0', '1n', '0n', '09.5']],
  cadena: [[], ['"a"', "'b'", '"use strict"', "'\\x41'", '"\\u{61}"', '"\\07"', '"\\8"', '"a\\\nb"', '""', '"__proto__"', '"constructor"']],
  plantilla: [['`a${<e>}b`', '`${<e>}${<e>}`', '`${<expresion>}`'], ['`a`', '``', '`\\u{61}`', '`\\01`', '`\\xg`']],
  regex: [[], ['/a/', '/[/]/g', '/=/', '/a\\/b/gi', '/a/gg', '/(?:a)/u']],
  clave: [['[<e>]', '[<e>]'], ['a', 'b', 'get', 'set', 'static', 'async', '"a"', '1', '0x1', '1n', 'constructor', '__proto__', '"__proto__"', 'if',
    'await', 'yield', 'prototype', '"constructor"', '"prototype"', 'cl\\u0061ss']],
  privado: [[], ['#a', '#a', '#b', '#c', '#constructor']],
  expresion: [['<e>, <e>', '<e>', '<e>'], ['a']],
  e: [['<nombre>', '<nombre>', '<numero>', '<cadena>', '<plantilla>', '<regex>', '(<expresion>)', '(<expresion>)', '[<elementos>]', '{<propiedades>}',
    '({<propiedades>})', '<funcion>', '<flecha>', '<flecha>', '<flecha>', '(<flecha>)', '<clase>', '<e> + <e>', '<e> * <e>', '<e> ** <e>', '<e> ?? <e>', '<e> || <e>', '<e> && <e>',
    '<e> in <e>', '<e> instanceof <e>', '<e> < <e>', '<e> == <e>', '-<e>', '!<e>', 'typeof <e>', 'delete <e>', 'void <e>', '++<e>', '<e>++', '<e>--',
    '<e> ? <e> : <e>', '<e>(<argumentos>) = <e>', '<patron> = <e>', '<patron> = <e>', '<e> = <e>', '<nombre> = <e>', '<e> += <e>', '<e> ||= <e>', '<e> ??= <e>', '<e>(<argumentos>)', '<nombre>(<argumentos>)',
    '<e>.<clave>', '<e>.<nombre>', '<e>[<expresion>]', '<e>?.<nombre>', '<e>?.[<e>]', '<e>?.(<argumentos>)', '<e><plantilla>', 'new <e>', 'new <e>(<argumentos>)', 'new.target',
    'yield <e>', 'yield* <e>', 'await <e>', 'super.<nombre>', 'super(<argumentos>)', 'super[<e>]', 'import(<e>)', 'import.meta', '<privado> in <e>', '<e>.<privado>', 'this.<privado>', '<e>?.<privado>'],
  ['a', 'b', '1', 'this', 'null', '[]', '{}', '({})', 'eval', 'arguments', 'yield', 'await', '""', 'new.target', '()=>1', 'function(){}', 'async', 'let']],
  elementos: [['<e>', '<e>, <e>', '<e>, ...<e>', '...<e>, <e>', ', <e>', '<e>,,', '(<e>), <patron>', '<patron> = <e>', '...<patron>', '...<e>,'], ['', 'a', 'a = 1', ',', '...a', '(a)', 'a.b', '[a]', '{a}', 'a()', 'a() = 1', '(a) = 1']],
  argumentos: [['<e>', '<e>, <e>', '...<e>', '<e>, ...<e>', '<e>,'], ['', 'a', 'a, b', 'a = 1', '{a}', '...a']],
  propiedades: [['<propiedad>', '<propiedad>, <propiedad>', '<propiedad>, <propiedad>, <propiedad>', '<propiedad>,'], ['', 'a', 'a = 1', 'a, b', 'a: 1', '...a', 'a: b()', 'a: b() = 1', 'a: (b) = 1']],
  propiedad: [['<nombre>', '<clave>: <e>', '<clave>: <e>', '<nombre> = <e>', '...<e>', '<clave>(<params>) {<cuerpo>}', 'get <clave>() {<cuerpo>}', 'set <clave>(<params>) {<cuerpo>}',
    '*<clave>(<params>) {<cuerpo>}', 'async <clave>(<params>) {<cuerpo>}', 'async *<clave>(<params>) {<cuerpo>}', '__proto__: <e>', '<clave>: <patron>', '<clave>: <patron> = <e>'], ['a', 'b: 1', 'c = 2', '...a']],
  patron: [['[<patrones>]', '{<propsPatron>}', '<nombre>', '[<patrones>]', '{<propsPatron>}'], ['a', 'b', 'c', '[]', '{}', '[a]', '{a}', 'x', 'eval']],
  patrones: [['<elemPatron>', '<elemPatron>, <elemPatron>', '<elemPatron>, ...<patron>', ', <elemPatron>', '...<patron>', '<elemPatron>,'], ['', 'a', 'a, b', 'a, a', '...a', ',']],
  elemPatron: [['<patron>', '<patron> = <e>', '<e>'], ['a', 'a = 1', 'b', 'a.b', '(a)', 'a()', 'a() = 1']],
  propsPatron: [['<propPatron>', '<propPatron>, <propPatron>', '<propPatron>, ...<nombre>', '...<nombre>', '<propPatron>,'], ['', 'a', 'a, b', 'a = 1', '...a', 'a, a']],
  propPatron: [['<nombre>', '<nombre> = <e>', '<clave>: <patron>', '<clave>: <patron> = <e>', '<clave>: <e>'], ['a', 'b = 1', 'a: b']],
  params: [['<elemPatron>', '<elemPatron>, <elemPatron>', '<patron>, <patron>', '<elemPatron>, ...<patron>', '...<patron>', '<patron> = <e>', '<elemPatron>,'], ['', '', 'a', 'a, b', 'a, a', '...a', 'a = 1', '{a}', 'a, ', '[a, a]', 'eval']],
  flecha: [['<nombre> => <e>', '(<params>) => <e>', '(<params>) => {<cuerpo>}', 'async <nombre> => <e>', 'async (<params>) => <e>', 'async (<params>) => {<cuerpo>}', '(<argumentos>) => <e>', '(<elementos>) => <e>', 'async (<argumentos>) => <e>',
    '(<params>)\n=> <e>', 'async\n(<params>) => <e>'], ['a => 1', '() => {}', '(a, b) => a', 'async a => a']],
  funcion: [['function (<params>) {<cuerpo>}', 'function <nombre>(<params>) {<cuerpo>}', 'function* (<params>) {<cuerpo>}', 'async function (<params>) {<cuerpo>}', 'async function* (<params>) {<cuerpo>}',
    'function* <nombre>(<params>) {<cuerpo>}', 'async function <nombre>(<params>) {<cuerpo>}'], ['function () {}', 'function* () {}', 'async function () {}']],
  cuerpo: [['<s>', '<s><s>', '<s><s><s>', '"use strict"; <s>', 'return <e>;', '"\\01"; "use strict"; <s>'], ['', '', 'a', 'return', '"use strict"', 'yield', 'await', 'let a', 'var a']],
  clase: [['class {<miembros>}', 'class <nombre> {<miembros>}', 'class extends <e> {<miembros>}', 'class <nombre> extends <e> {<miembros>}'], ['class {}', 'class A {}', 'class extends a {}']],
  miembros: [['<miembro>', '<miembro><miembro>', '<miembro><miembro><miembro>', '<miembro>;<miembro>'], ['', '', ';', 'constructor() {}', '#a']],
  miembro: [['<clave>(<params>) {<cuerpo>}', 'constructor(<params>) {<cuerpo>}', 'constructor(<params>) {super(<argumentos>); <cuerpo>}', 'get <clave>() {<cuerpo>}', 'set <clave>(<elemPatron>) {<cuerpo>}', '*<clave>(<params>) {<cuerpo>}',
    'async <clave>(<params>) {<cuerpo>}', 'async *<clave>(<params>) {<cuerpo>}', 'static <clave>(<params>) {<cuerpo>}', 'static get <clave>() {<cuerpo>}', '<clave> = <e>;', '<clave>;', '<clave>\n', 'static <clave> = <e>;', 'static <clave>;',
    'static {<cuerpo>}', '<privado>;', '<privado> = <e>;', '<privado>(<params>) {<cuerpo>}', 'get <privado>() {<cuerpo>}', 'set <privado>(<elemPatron>) {<cuerpo>}', 'static <privado>;', 'static get <privado>() {}', 'static set <privado>(a) {}',
    'static async *<privado>() {}'], ['a;', 'b() {}', 'static {}', '#a;', 'get a() {}', 'static\n']],
  s: [['<e>;', '<e>;', '<expresion>\n', 'var <patron> = <e>;', 'let <patron> = <e>;', 'const <patron> = <e>;', 'let <nombre>;', 'var <nombre>;', 'let <nombre> = <e>, <patron> = <e>;', 'const <nombre>;', 'function <nombre>(<params>) {<cuerpo>}',
    'function <nombre>(<params>) {<cuerpo>}', 'async function <nombre>(<params>) {<cuerpo>}', 'function* <nombre>(<params>) {<cuerpo>}', 'class <nombre> {<miembros>}', 'class <nombre> extends <e> {<miembros>}', '{<cuerpo>}', '{<cuerpo>}', 'if (<e>) <s>', 'if (<e>) <s> else <s>',
    'for (<s2>; <e>; <e>) <s>', 'for (var <patron> of <e>) <s>', 'for (let <patron> of <e>) <s>', 'for (const <patron> in <e>) <s>', 'for (<patron> of <e>) <s>', 'for (<e> in <e>) <s>', 'for (<e> of <e>) <s>', 'for (var <nombre> = <e> in <e>) <s>',
    'for await (<e> of <e>) <s>', 'for await (const <patron> of <e>) <s>', 'for (let <nombre>, <nombre>;;) <s>', 'while (<e>) <s>', 'do <s> while (<e>)', 'do <s> while (<e>) <s>', 'switch (<e>) {case <e>: <cuerpo> default: <cuerpo>}', 'switch (<e>) {default: <cuerpo> case 1: <cuerpo>}',
    'try {<cuerpo>} catch (<patron>) {<cuerpo>}', 'try {<cuerpo>} catch (<nombre>) {<cuerpo>}', 'try {<cuerpo>} catch {<cuerpo>}', 'try {<cuerpo>} finally {<cuerpo>}', 'with (<e>) <s>', '<nombre>: <s>', 'a: <s>', 'a: while (1) {<cuerpo> continue a}', 'break;', 'continue;', 'break a;', 'continue a;',
    'while (1) {<cuerpo> break;}', 'throw <e>;', 'return <e>;', 'debugger;', 'let\n<nombre>', 'let\n[<elementos>] = <e>', 'async\nfunction <nombre>() {}', '<e>\n++\n<e>', '<e>\n(<e>)', '<e>\n/<e>/a'],
  [';', 'a', 'a;', 'a\n', '{}', 'var a;', 'let a;', 'let b;', 'function a() {}', 'function b() {}', 'class a {}', 'break;', 'var b', 'const c = 1;']],
  s2: [['<e>', 'let <nombre> = <e>', 'var <patron> = <e>', 'const <patron> = <e>'], ['', 'a', 'let a', 'var b = 1']],
  item: [['<s>', '<s>', '<s>', 'import <nombre> from "m";', 'import {<nombre>} from "m";', 'import {<clave> as <nombre>} from "m";', 'import * as <nombre> from "m";', 'import a, {b} from "m" with {type: "json"};', 'import "m";',
    'export {<nombre>};', 'export {<nombre> as <clave>};', 'export {<clave>} from "m";', 'export {<clave> as <clave>} from "m";', 'export * from "m";', 'export * as <clave> from "m";', 'export default <e>;', 'export default <funcion>',
    'export default <clase>', 'export var <patron> = <e>;', 'export let <nombre>;', 'export const <patron> = <e>;', 'export function <nombre>() {<cuerpo>}', 'export class <nombre> {<miembros>}', 'export async function <nombre>() {}'],
  ['a', 'export {a}', 'var a', 'let b', 'export var c']],
  programa: [['<s>', '<s><s>', '<s><s>', '<s>\n<s>\n<s>', '"use strict"; <s>', '<s> // fin'], ['a']],
  modulo: [['<item>', '<item>\n<item>', '<item>\n<item>\n<item>'], ['a']],
};

/** Desarrolla un símbolo de la gramática. */
export function generar(r, simbolo, fondo) {
  const [grandes, chicos] = G[simbolo];
  const lista = grandes.length && (fondo > 0 || !chicos.length) && r.real() < 0.85 ? grandes : chicos.length ? chicos : grandes;
  return r.uno(lista).replace(/<(\w+)>/g, (_, hijo) => generar(r, hijo, fondo - 1));
}

const SIMBOLO = /\s+|\/\/.*|\/\*[^]*?\*\/|[\p{ID_Start}$_#\\][\p{ID_Continue}$\\{}]*|(?:\d[\w.]*)|"(?:[^"\\\n]|\\[^])*"|'(?:[^'\\\n]|\\[^])*'|=>|\.\.\.|\?\.|\?\?=?|&&=?|\|\|=?|\*\*=?|[=!]==?|[<>]{1,3}=?|\+\+|--|[+\-*/%&|^]=|[^]/gu;
const SUELTOS = ['(', ')', '[', ']', '{', '}', ',', ';', ':', '.', '=>', '=', '?', '?.', '...', '+', '-', '*', '**', '/', '++', '!', '`', '${', '#a', '\n', '<!--', '-->', 'a', 'b', 'let', 'const', 'var', 'yield', 'await', 'async',
  'of', 'in', 'static', 'get', 'function', 'class', 'new', 'super', 'this', 'return', 'eval', 'arguments', 'if', 'else', 'for', 'while', 'break', 'case', 'default', 'import', 'export', 'extends', '1', '"a"', '"use strict"', 'enum', '||', '??', '&&', '+=', '??=', '\\', '@', '\u2028'];

/** Cambia de uno a tres símbolos de un programa. */
export function mutar(r, programa) {
  const partes = programa.match(SIMBOLO) ?? [];
  for (let veces = 1 + r.menor(3); veces > 0; veces--) {
    const i = r.menor(partes.length + 1), otro = () => (r.real() < 0.6 || !partes.length ? r.uno(SUELTOS) : r.uno(partes));
    switch (r.menor(5)) {
      case 0: partes.splice(i, 1); break;
      case 1: partes.splice(i, 0, otro()); break;
      case 2: partes[i] = otro(); break;
      case 3: if (partes[i]) partes.splice(i, 0, partes[i]); break;
      default: { const j = r.menor(partes.length + 1); [partes[i], partes[j]] = [partes[j] ?? '', partes[i] ?? '']; }
    }
  }
  return partes.join('');
}
