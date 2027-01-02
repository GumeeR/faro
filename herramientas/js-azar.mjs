#!/usr/bin/env node
// Programas al azar que se ejecutan en Node y en `crates/js`, para comparar lo que escriben.
//
//   node herramientas/js-azar.mjs                     200 programas
//   node herramientas/js-azar.mjs --semilla 7 --programas 500
//   node herramientas/js-azar.mjs --semilla 7 --ver 12        enseña el programa 12 de esa tanda y sus dos salidas
//   node herramientas/js-azar.mjs --semilla 7 --desde 300    del 300 al 499
//   node herramientas/js-azar.mjs --semilla 7 --ver 12 --solo-texto    lo mismo, sin ejecutarlo
//   node herramientas/js-azar.mjs --sin-mensajes              no compara el texto de los errores, solo su clase
//
// Los programas son correctos y acaban siempre: cada bucle cuenta sus vueltas. Mezclan sin criterio lo que en un programa de
// verdad nunca va junto, que es donde aparecen los fallos. Todos los de una tanda van en un solo archivo, y cada motor lo
// ejecuta una vez. El de Faro es el ejemplo `faro-js`, con `cargo run`; las variables de entorno habituales
// (`CARGO_TARGET_DIR`) valen también aquí.
import { spawnSync } from 'node:child_process';
import { mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const option = (name, value) => { const at = process.argv.indexOf('--' + name); return at < 0 ? value : Number(process.argv[at + 1]); };
const seed = option('semilla', 1), shown = option('ver', -1), isShowing = shown >= 0;
const [first, count] = isShowing ? [shown, 1] : [option('desde', 0), option('programas', 200)];
const printOnly = process.argv.includes('--solo-texto'), withMessages = !process.argv.includes('--sin-mensajes');

// ---------------------------------------------------------------------- el azar

/** Generador reproducible (mulberry32). */
class Random {
  constructor(seed) { this.state = seed >>> 0; }
  real() {
    this.state = (this.state + 0x6d2b79f5) | 0;
    let t = Math.imul(this.state ^ (this.state >>> 15), 1 | this.state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  }
  below(n) { return Math.floor(this.real() * n); }
  chance(p) { return this.real() < p; }
  pick(list) { return list[this.below(list.length)]; }
  /** Elige según el peso: `[[3, a], [1, b]]`. */
  weighted(list) {
    let at = this.real() * list.reduce((sum, [weight]) => sum + weight, 0);
    for (const [weight, item] of list) if ((at -= weight) < 0) return item;
    return list.at(-1)[1];
  }
}

// ---------------------------------------------------------------------- el generador

const NUMBERS = ['0', '1', '2', '3', '5', '7', '10', '-1', '-2', '0.5', '1.5', '-0', 'NaN', 'Infinity', '-Infinity', '255', '1e21', '1e-7', '2147483647', '-2147483648', '4294967295', '4294967296', '9007199254740991', '0.1', '1/3', '123456789.125', '5e-324'];
const STRINGS = [`''`, `'a'`, `'abc'`, `'b,c'`, `'10'`, `'-3.5'`, `' 7 '`, `'0x1f'`, `'ñandú'`, `'😀x'`, `'length'`, `'x'`, `'toString'`, `'__proto__'`, `'\\n'`, `'A b C'`, `'1e3'`, `'undefined'`, `'constructor'`, `'0'`, `'\\ud83d'`];
const KEYS = ['x', 'y', 'z', 'k', 'length', '0', '1', '2', 'name', 'value'];
const BINARY = ['+', '+', '+', '-', '*', '/', '%', '**', '&', '|', '^', '<<', '>>', '>>>', '<', '>', '<=', '>=', '==', '!=', '===', '!==', '&&', '||', '??', ','];
const ASSIGN = ['=', '=', '=', '+=', '-=', '*=', '/=', '%=', '&=', '|=', '^=', '<<=', '>>=', '>>>=', '&&=', '||=', '??=', '**='];
const STRING_METHODS = [['at', 'n'], ['charAt', 'n'], ['charCodeAt', 'n'], ['codePointAt', 'n'], ['concat', 'aa'], ['endsWith', 'sn'], ['includes', 'sn'], ['indexOf', 'sn'], ['lastIndexOf', 'sn'], ['padEnd', 'ks'], ['padStart', 'ks'], ['repeat', 'k'], ['replace', 'sa'], ['replaceAll', 'sa'],
  ['slice', 'nn'], ['split', 'sk'], ['startsWith', 'sn'], ['substring', 'nn'], ['substr', 'nn'], ['toLowerCase', ''], ['toUpperCase', ''], ['trim', ''], ['trimEnd', ''], ['trimStart', ''], ['toString', ''], ['isWellFormed', ''], ['toWellFormed', ''], ['anchor', 's']];
const ARRAY_METHODS = [['at', 'n'], ['concat', 'aa'], ['copyWithin', 'nnn'], ['entries', ''], ['every', 'f'], ['fill', 'ann'], ['filter', 'f'], ['find', 'f'], ['findIndex', 'f'], ['findLast', 'f'], ['findLastIndex', 'f'], ['flat', 'k'], ['flatMap', 'f'], ['forEach', 'f'], ['includes', 'an'], ['indexOf', 'an'], ['join', 's'],
  ['keys', ''], ['lastIndexOf', 'an'], ['map', 'f'], ['pop', ''], ['push', 'aa'], ['reduce', 'fa'], ['reduceRight', 'fa'], ['reverse', ''], ['shift', ''], ['slice', 'nn'], ['some', 'f'], ['sort', ''], ['sort', 'f'], ['splice', 'nna'], ['toReversed', ''], ['toSorted', 'f'], ['toSpliced', 'nna'], ['toString', ''], ['unshift', 'aa'], ['values', ''], ['with', 'na']];
const NUMBER_METHODS = [['toFixed', 'k'], ['toString', ''], ['toPrecision', 'p'], ['toExponential', 'k'], ['valueOf', '']];
const STATICS = ['Object.keys(<a>)', 'Object.values(<a>)', 'Object.entries(<o>)', 'Object.assign(<o>, <a>)', 'Object.freeze(<a>)', 'Object.isFrozen(<a>)', 'Object.seal(<o>)', 'Object.getOwnPropertyNames(<o>)', 'Object.getOwnPropertyDescriptor(<o>, <key>)', 'Object.getOwnPropertyDescriptors(<o>)', 'Object.getPrototypeOf(<o>) === Object.prototype', 'Object.is(<a>, <a>)', 'Object.hasOwn(<o>, <key>)',
  'Object.fromEntries(Object.entries(<o>))', 'Object.create(<o>)', 'Object.defineProperty(<o>, <key>, <descriptor>)', 'Object.preventExtensions(<o>)', 'Object.groupBy(<A>, <f>)', 'Reflect.ownKeys(<o>)', 'Reflect.has(<o>, <key>)', 'Reflect.get(<o>, <key>, <o>)', 'Reflect.set(<o>, <key>, <a>)', 'Reflect.deleteProperty(<o>, <key>)', 'Reflect.apply(<f>, <a>, <A>)', 'Reflect.construct(Array, <A>)', 'Reflect.defineProperty(<o>, <key>, <descriptor>)',
  'Array.isArray(<a>)', 'Array.from(<A>, <f>)', 'Array.from({ length: <k> }, <f>)', 'Array.of(<a>, <a>)', 'Number(<a>)', 'String(<a>)', 'Boolean(<a>)', 'Number.isInteger(<a>)', 'Number.isSafeInteger(<n>)', 'parseInt(<a>, <k>)', 'parseFloat(<a>)', 'isNaN(<a>)', 'Math.max(<n>, <a>)', 'Math.min(<n>, <n>)', 'Math.floor(<n>)', 'Math.round(<n>)', 'Math.trunc(<n>)', 'Math.sign(<n>)', 'Math.abs(<n>)', 'Math.sqrt(<n>)', 'Math.imul(<n>, <n>)', 'Math.clz32(<n>)', 'Math.fround(<n>)', 'Math.hypot(<n>, <n>)', 'Math.ceil(<n>)',
  'JSON.stringify(<a>)', 'JSON.stringify(<o>, null, <k>)', 'JSON.stringify(<a>, <f>)', 'JSON.parse(JSON.stringify(<o>) ?? "1")', 'JSON.parse(<s>)', 'new Map(Object.entries(<o>))', 'new Set(<A>)', 'new Set(<A>).union(new Set(<A>))', 'new Map([[<a>, <a>]]).get(<a>)', '[...new Set(<s>)]', 'BigInt(<k>) ** 20n', 'BigInt.asIntN(8, BigInt(<k>) * 77n)', 'BigInt(<a>)', 'encodeURIComponent(<s>)', 'escape(<s>)', 'String.fromCharCode(<n>, <n>)', 'String.raw({ raw: <s> }, <a>, <a>)', 'Symbol(<s>).toString()',
  '[...<A>].entries().map(<f>).take(<k>).toArray()', 'Iterator.from(<A>).filter(<f>).drop(<k>).toArray()', 'structuredCloneish(<a>)', 'spy(<o>)', 'spy(<A>)', 'Array.prototype.concat.call(<a>, <A>)', 'Array.prototype.slice.call(<o>, <n>)', 'Array.prototype.join.call(<a>, <s>)', 'Array.prototype.push.call(<o>, <a>)', 'Object.prototype.toString.call(<a>)', 'Function.prototype.call.call(<f>, <a>, <a>)', 'Function.prototype.apply.call(<f>, <a>, <A>)', 'Function.prototype.call.apply(<f>, <A>)', 'Function.prototype.apply.call(<f>, <a>, <a>)', 'new Proxy(<o>, {})', 'new Error(<s>).message', 'new WeakMap([[<o>, <a>]]) instanceof WeakMap', 'globalThis.undefined'];

class Generator {
  constructor(random) { this.r = random; this.ids = 0; this.vars = []; this.funcs = []; this.depth = 0; this.inLoop = []; this.inFunction = 0; this.mode = 'normal'; this.privates = []; }

  id(prefix) { return prefix + this.ids++; }
  variable() { return this.vars.length ? this.r.pick(this.vars).name : '0'; }
  assignable() { const list = this.vars.filter(v => !v.isConst); return list.length ? this.r.pick(list).name : 'globalThis.leak'; }

  /** Sustituye los huecos de una plantilla: `<n>` es un número, `<s>` un texto, `<A>` un array, `<o>` un objeto… */
  fill(template) {
    return template.replace(/<(\w+)>/g, (_, kind) => ({ a: () => this.expr(), n: () => this.number(), s: () => this.string(), A: () => this.array(), o: () => this.object(), f: () => this.callback(), k: () => String(this.r.below(5)), p: () => String(1 + this.r.below(20)), key: () => this.key(), descriptor: () => this.descriptor() })[kind]());
  }

  key() { return this.r.chance(0.7) ? `'${this.r.pick(KEYS)}'` : this.r.chance(0.5) ? this.number() : this.string(); }
  number() { return this.nested(() => this.r.weighted([[4, () => this.r.pick(NUMBERS)], [2, () => this.variable()], [1, () => `(${this.number()} ${this.r.pick(['+', '-', '*', '/', '%', '|', '>>', '**'])} ${this.number()})`], [1, () => `${this.array()}.length`]])(), () => this.r.pick(NUMBERS)); }
  string() { return this.nested(() => this.r.weighted([[4, () => this.r.pick(STRINGS)], [2, () => this.variable()], [1, () => `\`${this.r.pick(['', 'p', '\\n'])}\${${this.expr()}}${this.r.pick(['', 'q'])}\``], [1, () => `(${this.string()} + ${this.expr()})`], [1, () => `String(${this.expr()})`], [1, () => `typeof ${this.expr()}`]])(), () => this.r.pick(STRINGS)); }
  array() { return this.nested(() => this.r.weighted([[4, () => `[${this.elements()}]`], [2, () => this.variable()], [1, () => `Array(${this.r.below(4)})`], [1, () => `[...${this.array()}]`], [1, () => `${this.string()}.split('')`], [1, () => `Object.keys(${this.object()})`]])(), () => this.r.pick(['[]', '[1, 2, 3]', `['b', 'a']`, '[, 1]'])); }
  elements() { return Array.from({ length: this.r.below(4) }, () => this.r.weighted([[6, () => this.expr()], [1, () => ''], [1, () => '...' + this.array()]])()).join(', '); }
  object() { return this.nested(() => this.r.weighted([[5, () => `{ ${this.properties()} }`], [2, () => this.variable()], [1, () => `Object.create(${this.object()})`], [1, () => this.funcs.length ? `new ${this.r.pick(this.funcs)}(${this.args()})` : '{}']])().replace(/^\{.*\}$/s, '($&)'), () => this.r.pick(['({})', '({ x: 1 })', '({ y: 2, x: "s" })'])); }
  properties() {
    // V8 define los accesores que van detrás de una propagación después de lo demás, y no en su orden: aquí no se mezclan.
    const hasSpread = this.r.chance(0.3), accessor = hasSpread ? 0 : 1;
    return Array.from({ length: this.r.below(4) }, () => this.r.weighted([
      [6, () => `${this.propertyName()}: ${this.expr()}`], [accessor, () => `get ${this.propertyName()}() { ${this.body(1)} }`], [accessor, () => `set ${this.propertyName()}(v) { log('set', v); }`], [1, () => `${this.propertyName()}(a, b) { ${this.body(1)} }`],
      [1 - accessor, () => `...${this.object()}`], [1, () => `*${this.propertyName()}() { yield ${this.simple()}; }`], [1, () => `__proto__: ${this.object()}`], [1, () => { const v = this.vars.filter(v => /^\w+$/.test(v.name)); return v.length ? this.r.pick(v).name : 'x: 1'; }]])()).filter((p, i, all) => !p.startsWith('__proto__') || all.findIndex(q => q.startsWith('__proto__')) === i).join(', ');
  }
  propertyName() { return this.r.weighted([[6, () => { const k = this.r.pick(KEYS); return k; }], [1, () => `[${this.expr()}]`], [1, () => this.r.pick([`'a b'`, '1.5', '0x10'])]])(); }
  descriptor() { const parts = []; if (this.r.chance(0.3)) parts.push(`get() { return ${this.simple()}; }`); else parts.push(`value: ${this.simple()}`, ...(this.r.chance(0.5) ? [`writable: ${this.r.chance(0.5)}`] : [])); if (this.r.chance(0.5)) parts.push(`enumerable: ${this.r.chance(0.5)}`); if (this.r.chance(0.5)) parts.push(`configurable: ${this.r.chance(0.5)}`); return `{ ${parts.join(', ')} }`; }
  simple() { return this.r.pick([...NUMBERS.slice(0, 12), ...STRINGS.slice(0, 6), 'null', 'undefined', 'true', this.variable(), this.variable()]); }
  args() { return Array.from({ length: this.r.below(4) }, () => (this.r.chance(0.12) ? '...' + this.array() : this.expr())).join(', '); }

  /** Limita la profundidad: al llegar al fondo se usa lo que no crece. */
  nested(big, small) { if (this.depth > 4 || this.r.chance(this.depth * 0.09)) return small(); this.depth++; try { return big(); } finally { this.depth--; } }

  /** Una función para pasarla a un método. */
  callback() {
    return this.nested(() => this.r.weighted([
      [4, () => { const [a, b] = [this.id('p'), this.id('p')]; return this.scope([a, b], () => `(${a}, ${b}) => ${this.arrowValue()}`); }], [1, () => { const a = this.id('p'); return this.scope([a], () => `function (${a}) { ${this.body(2)} }`); }],
      [1, () => (this.funcs.length ? this.r.pick(this.funcs) : 'String')], [1, () => this.r.pick(['String', 'Number', 'Boolean', 'parseInt', 'Array.of', '(a, b) => (a > b ? 1 : -1)', '(a, b) => b - a', 'Object', 'isNaN', '(x => x)', 'log'])]])(), () => this.r.pick(['(x => x)', 'String', '((a, b) => a + b)', '(() => true)', '((a, b) => a - b)']));
  }
  arrowValue() { const e = this.expr(); return e.startsWith('{') ? `(${e})` : e; }
  scope(names, make, isConst = false) { const old = this.vars.length; for (const name of names) this.vars.push({ name, isConst }); try { return make(); } finally { this.vars.length = old; } }

  method(table, target) { const [name, kinds] = this.r.pick(table); const given = [...kinds].slice(0, this.r.chance(0.8) ? kinds.length : this.r.below(kinds.length + 1)); return `${target}${this.r.chance(0.1) ? '?.' : '.'}${name}(${given.map(kind => this.fill(`<${kind}>`)).join(', ')})`; }

  expr() {
    return this.nested(() => this.r.weighted([
      [6, () => this.variable()], [3, () => this.number()], [3, () => this.string()], [3, () => this.array()], [3, () => this.object()], [2, () => this.r.pick(['true', 'false', 'null', 'undefined', '10n', '-3n', 'Symbol.iterator'])],
      [6, () => `(${this.expr()} ${this.r.pick(BINARY)} ${this.expr()})`], [1, () => `(${this.expr()} ? ${this.expr()} : ${this.expr()})`], [2, () => `${this.r.pick(['-', '+', '!', '~', 'typeof ', 'void '])}${this.wrap(this.expr())}`], [2, () => `(${this.assignable()} ${this.r.pick(ASSIGN)} ${this.expr()})`],
      [1, () => `${this.assignable()}${this.r.pick(['++', '--'])}`], [1, () => `${this.r.pick(['++', '--'])}${this.assignable()}`], [3, () => `${this.wrap(this.expr())}${this.r.chance(0.3) ? '?.' : ''}[${this.key()}]`], [3, () => `${this.variable()}${this.r.chance(0.4) ? '?.' : '.'}${this.r.pick(KEYS.filter(k => /^[a-z]/.test(k)))}`],
      [4, () => this.method(STRING_METHODS, this.wrap(this.string()))], [6, () => this.method(ARRAY_METHODS, this.wrap(this.array()))], [2, () => this.method(NUMBER_METHODS, `(${this.number()})`)], [8, () => this.fill(this.r.pick(STATICS))],
      [2, () => (this.funcs.length ? `${this.r.pick(this.funcs)}(${this.args()})` : '0')], [1, () => `(${this.callback()})(${this.args()})`], [1, () => `(${this.pattern(true)} = ${this.r.chance(0.6) ? this.array() : this.object()})`.replace(/^\((\{.*)/s, '($1')], [1, () => `(${this.key()} in ${this.object()})`],
      [1, () => `delete ${this.variable()}[${this.key()}]`], [1, () => `(${this.expr()} instanceof ${this.r.pick(['Object', 'Array', 'Function', 'Map', ...this.funcs])})`], [1, () => `[...(function* () { ${this.generatorBody()} })()]`], [1, () => `log\`a\${${this.expr()}}b\``], [1, () => `eval(${JSON.stringify(this.simple())})`], [1, () => `(${this.expr()}, ${this.expr()})`],
      [1, () => `(${this.classExpression()})`], [1, () => (this.privates.length ? `this?.${this.r.pick(this.privates)}` : 'self(this)')], [1, () => `new ${this.r.pick(['Array', 'Object', 'Map', 'Set', 'String', 'Number', 'Error', ...this.funcs])}(${this.simple()})`]])(), () => this.simple());
  }
  wrap(text) { return /^[\w.]+$|^[[(].*[\])]$/s.test(text) && !/^\d/.test(text) ? text : `(${text})`; }
  generatorBody() { const n = this.id('g'); return this.scope([n], () => this.r.pick([() => `yield ${this.expr()}; yield* ${this.array()};`, () => `for (let ${n} = 0; ${n} < 3 && tick(); ${n}++) yield ${this.expr()};`, () => `try { yield ${this.expr()}; } finally { log('fin'); }`, () => `const r = yield ${this.simple()}; return r;`])()); }

  /** Un patrón de desestructuración. `isAssignment` si va a variables que ya existen. */
  pattern(isAssignment, names = []) {
    const target = depth => { if (isAssignment) return this.r.chance(0.8) ? this.assignable() : `${this.variable()}[${this.key()}]`; if (depth < 1 && this.r.chance(0.25)) return pattern(depth + 1); const name = this.id('d'); names.push(name); return name; };
    const item = depth => target(depth) + (this.r.chance(0.3) ? ` = ${this.simple()}` : '');
    const pattern = depth => { const items = this.r.below(3) + 1; if (this.r.chance(0.5)) return `[${[...Array.from({ length: items }, () => (this.r.chance(0.1) ? '' : item(depth))), ...(this.r.chance(0.3) ? ['...' + target(9)] : [])].join(', ')}]`; return `{ ${[...Array.from({ length: items }, () => `${this.r.chance(0.85) ? this.r.pick(KEYS) : `[self(${this.key()})]`}: ${item(depth)}`), ...(this.r.chance(0.2) && !isAssignment ? ['...' + (() => { const name = this.id('d'); names.push(name); return name; })()] : [])].join(', ')} }`; };
    return pattern(0);
  }

  params() { const names = [], list = Array.from({ length: this.r.below(4) }, () => { if (this.r.chance(0.2)) return this.pattern(false, names) + (this.r.chance(0.7) ? ` = ${this.r.pick(['[]', '{}', '[1, 2]', '{ x: 1 }'])}` : ''); const name = this.id('p'); names.push(name); return name + (this.r.chance(0.25) ? ` = ${this.scope(names.slice(0, -1), () => this.simple())}` : ''); }); if (this.r.chance(0.2)) { const name = this.id('p'); names.push(name); list.push('...' + name); } return [names, list.join(', ')]; }
  body(size) { const old = [this.inLoop, this.inFunction]; this.inLoop = []; this.inFunction = 1; try { return `tick(); ${this.statements(size)} return ${this.expr()};`; } finally { [this.inLoop, this.inFunction] = old; } }
  classExpression(name = '') {
    const old = this.privates, field = '#' + this.id('q'), method = '#' + this.id('q'); this.privates = [...old, field];
    try {
      const members = Array.from({ length: 1 + this.r.below(4) }, () => this.r.weighted([
        [3, () => `${this.propertyName()} = ${this.expr()};`], [3, () => { const [names, params] = this.params(); return `${this.propertyName()}(${params}) { ${this.scope(names, () => this.body(1))} }`; }], [1, () => `get ${this.propertyName()}() { ${this.body(1)} }`], [1, () => `static ${this.r.pick(['x', 'y', 'z'])} = ${this.expr()};`], [1, () => `static { log('static', typeof this); }`], [1, () => `set ${this.propertyName()}(v) { this.${field} = v; }`], [1, () => `static make() { return new this(${this.simple()}); }`], [1, () => `*[Symbol.iterator]() { yield this.${field}; yield ${this.simple()}; }`]])()).filter(m => !/^(constructor|static (length|name))\b/.test(m));
      const base = this.r.chance(0.35) ? this.r.pick(['Array', 'Object', 'Map', 'Error', ...this.funcs.filter(f => /^C/.test(f))]) : null; const [names, params] = this.params();
      const constructor = this.r.chance(0.5) ? `constructor(${params}) { ${this.scope(names, () => `${base ? `super(${this.r.chance(0.5) ? this.simple() : ''}); ` : ''}this.made = ${this.expr()};`)} }` : '';
      return `class ${name} ${base ? `extends ${base} ` : ''}{ ${field} = ${this.simple()}; ${method}() { return this.${field}; } show() { return [this.${field}, this.${method}(), ${field} in this]; } ${constructor} ${members.join(' ')} }`;
    } finally { this.privates = old; }
  }

  statements(size) { return Array.from({ length: 1 + this.r.below(size) }, () => this.statement()).join(' '); }
  block(size) { const old = this.vars.length, funcs = this.funcs.length; try { return `{ ${this.statements(size)} }`; } finally { this.vars.length = old; this.funcs.length = funcs; } }
  loop(make) { const label = this.r.chance(0.3) ? this.id('L') : null; this.inLoop.push(label); this.depth++; try { return `${label ? label + ': ' : ''}${make()}`; } finally { this.inLoop.pop(); this.depth--; } }
  statement() {
    if (this.depth > 3) return this.r.pick([() => `log(${this.simple()});`, () => `${this.assignable()} = ${this.simple()};`])();
    return this.r.weighted([
      [5, () => `log(${this.expr()});`], [4, () => `${this.expr().replace(/^(function|class|\{|let\b|async)/, '0, $1')};`.replace(/^\(?\{/, '0, {')], [4, () => `${this.assignable()} ${this.r.pick(ASSIGN)} ${this.expr()};`],
      [3, () => { const name = this.id('v'), kind = this.r.pick(['let', 'const', 'var']), value = this.expr(); this.vars.push({ name, isConst: kind === 'const' }); return `${kind} ${name} = ${value};`; }],
      [2, () => { const names = [], pattern = this.pattern(false, names), value = this.r.chance(0.5) ? this.array() : this.object(), kind = this.r.pick(['let', 'const', 'var']); for (const name of names) this.vars.push({ name, isConst: kind === 'const' }); return `${kind} ${pattern} = ${value};`; }],
      [2, () => this.nest(() => this.indirect())], [2, () => `if (${this.expr()}) ${this.nest(() => this.block(2))}${this.r.chance(0.4) ? ` else ${this.nest(() => this.block(2))}` : ''}`], [2, () => this.loop(() => { const i = this.id('i'); return `for (let ${i} = 0; ${i} < ${1 + this.r.below(4)} && tick(); ${i}++) ${this.scope([i], () => this.block(2), true)}`; })], [1, () => this.loop(() => { const n = this.id('n'); return `for (const ${n} of ${this.array()}) { if (!tick()) break; ${this.scope([n], () => this.block(2), true)} }`; })],
      [1, () => this.loop(() => { const k = this.id('k'); return `for (const ${k} in ${this.object()}) { if (!tick()) break; ${this.scope([k], () => this.block(2), true)} }`; })], [1, () => this.loop(() => { const n = this.id('w'); return `{ let ${n} = ${this.r.below(4)}; ${this.r.chance(0.5) ? `while (${n}-- > 0 && tick())` : `do`} ${this.block(2)}${''} }`.replace(/do (\{.*\}) \}$/s, `do $1 while (${n}-- > 0 && tick()); }`); }).replace(/^(L\d+): \{ (let \w+ = \d;) /, '{ $2 $1: ')],
      [2, () => { const e = this.id('e'); const inner = this.nest(() => this.block(2)); return `try ${inner} ${this.r.chance(0.8) ? `catch (${e}) ${this.scope([e], () => `{ log(show(${e})); ${this.nest(() => this.statements(1))} }`)}${this.r.chance(0.3) ? ` finally ${this.nest(() => this.block(1))}` : ''}` : `finally ${this.nest(() => this.block(1))}`}`; }],
      [1, () => `throw ${this.r.pick([() => this.simple(), () => `new ${this.r.pick(['Error', 'TypeError', 'RangeError'])}(${this.string()})`])()};`.replace(/^/, `if (${this.simple()}) `)], [1, () => this.jump()],
      [2, () => { const name = this.id('f'), [names, params] = this.params(), kind = this.r.weighted([[5, 'function'], [1, 'function*']]); const text = `${kind} ${name}(${params}) { ${this.scope(names, () => (kind === 'function' ? this.body(2) : this.generatorBody()))} }`; this.funcs.push(name); return text; }], [1, () => { const name = this.id('C'), text = this.classExpression(name); this.funcs.push(name); return text; }],
      [1, () => `switch (${this.expr()}) { case ${this.simple()}: ${this.nest(() => this.block(1))} ${this.r.chance(0.5) ? 'break;' : ''} default: ${this.nest(() => this.block(1))} case ${this.simple()}: log('caso'); }`], [1, () => { const label = this.id('B'); return `${label}: { ${this.nest(() => this.block(2))} if (${this.simple()}) break ${label}; log('sigue'); }`; }],
      [1, () => `(async () => { try { log('a', await ${this.wrap(this.expr())}); } catch (e) { log('rechazo', show(e)); } })();`], [1, () => `Promise.${this.r.pick(['all', 'allSettled', 'race', 'any'])}([${this.elements()}]).then(v => log('todas', v), e => log('falla', show(e)));`], [1, () => `queueMicrotask(() => { try { log('micro', ${this.expr()}); } catch (e) { log('micro falla', show(e)); } });`]])();
  }
  /** Lo que llama a una función sin escribirla delante: getters, setters, `call`, `apply`, atadas, y los argumentos que pasan de una a otra. Se repite hasta que se traduce. */
  indirect() {
    const [o, f, g, b, i] = ['o', 'f', 'g', 'b', 'i'].map(p => this.id(p)), [names, params] = this.params(), strict = this.r.chance(0.3) ? `'use strict'; ` : '';
    const own = this.scope([...names, 'this.v'], () => this.r.pick([() => `return ${this.expr()};`, () => `return [this?.v, arguments.length, ${this.simple()}];`, () => `this.v = ${this.simple()}; return self(this);`, () => `if (${this.simple()}) throw ${this.simple()}; return ${this.expr()};`])());
    const get = this.r.pick(['return this.v;', `return ${f}.call(this, ${this.simple()});`, `delete this.x; return this.v;`, `this['k' + ${this.r.below(3)}] = 1; return this.v;`, `return ${this.simple()};`, `throw ${this.simple()};`, `return ${f}.apply(this, arguments);`]);
    const set = this.r.pick(['this.v = v;', `${f}.call(this, v); this.v = v;`, `return ${this.simple()};`, `throw v;`, `Object.defineProperty(this, 'x', { value: v, writable: true, configurable: true });`]);
    // Entre recibirlos y pasarlos, la función puede cambiar la variable que los tiene o lo que hay en ella.
    const touch = list => (this.r.chance(0.5) ? '' : this.r.pick([`${list}[0] = ${this.simple()}; `, `if (${list}.length > 1) ${list}.length = 1; `, `({ apply(x, l) { l[0] = ${this.simple()}; } }).apply(this, ${list}); `, `${f}(...${list}); `,
      ...(list === 'r' ? [`r = ${this.array()}; `, `if (${this.simple()}) r = [${this.simple()}]; `, `r.push(${this.simple()}); `, `[r] = [[...r, 1]]; `, `for (r of [[2], [3, 4]]); `, `const q = r; q[1] = ${this.simple()}; `] : [])]));
    const pass = this.r.pick([`function ${g}() { ${touch('arguments')}return ${f}.apply(this, arguments); }`, `function ${g}(...r) { ${touch('r')}return ${f}.apply(${this.simple()}, r); }`, `function ${g}(p, ...r) { ${touch('r')}return ${f}.call(p, ...r); }`, `function ${g}(...r) { ${touch('r')}return ${f}(${this.simple()}, ...r); }`, `function ${g}(p) { p = ${this.simple()}; ${touch('arguments')}return ${f}(...arguments); }`, `function ${g}(...r) { if (${this.variable()}) return r; return ${f}.apply(this, r); }`, `function* ${g}(...r) { yield ${f}(...r); ${touch('r')}yield ${f}.apply(this, arguments); }`]);
    const use = () => this.r.pick([() => `${o}.x`, () => `(${o}.x ${this.r.pick(ASSIGN)} ${this.simple()})`, () => `${o}.x${this.r.pick(['++', '--'])}`, () => `${this.r.pick([f, g])}.call(${this.r.pick([o, this.simple()])}${this.r.chance(0.7) ? ', ' + this.expr() : ''})`, () => `${this.r.pick([f, g, b])}.apply(${this.r.pick([o, this.simple()])}, ${this.r.chance(0.8) ? this.array() : this.simple()})`, () => `${b}(${this.args()})`, () => `${g}(${this.args()})`, () => `Reflect.apply(${this.r.pick([f, g, b])}, ${o}, ${this.array()})`, () => `new ${b}(${this.simple()})`, () => `${f}(${this.simple()}, ...${this.array()})`])();
    const made = this.r.pick([`{ v: ${this.simple()}, get x() { ${get} }, set x(v) { ${set} } }`, `Object.create({ get x() { ${get} }, set x(v) { ${set} } }, { v: { value: ${this.simple()}, writable: true } })`, `new (class extends class { get x() { ${get} } set x(v) { ${set} } } { v = ${this.simple()}; get x() { return super.x; } set x(v) { super.x = v; } })()`]);
    const uses = Array.from({ length: 1 + this.r.below(3) }, use), shown = this.id('s');
    return `{ function ${f}(${params}) { ${strict && /^[\w, ]*$/.test(params) ? strict : ''}${own} } ${pass} const ${b} = ${this.r.pick([f, g])}.bind(${this.simple()}${this.r.chance(0.5) ? ', ' + this.simple() : ''}); let ${o} = ${made}, ${shown}; for (let ${i} = 0; ${i} < 90; ${i}++) { ${this.r.chance(0.2) ? `if (${i} === 70) ${o} = ${this.object()}; ` : ''}try { ${shown} = [${uses.join(', ')}].map(self); } catch (e) { ${shown} = show(e); } } log(${shown}); log(${o}); }`;
  }
  nest(make) { this.depth++; try { return make(); } finally { this.depth--; } }
  jump() { if (this.inLoop.length && this.r.chance(0.7)) { const label = this.r.pick(this.inLoop); return `if (${this.simple()}) ${this.r.pick(['break', 'continue'])}${label ? ' ' + label : ''};`; } return this.inFunction ? `if (${this.simple()}) return ${this.simple()};` : ';'; }

  program() {
    const kinds = [() => this.number(), () => this.string(), () => this.array(), () => this.object(), () => this.expr()];
    let text = kinds.map((make, i) => { const value = make(), name = 'abcde'[i]; this.vars.push({ name, isConst: false }); return `let ${name}; try { ${name} = ${value}; } catch (e) { log('!', show(e)); }`; }).join('\n');
    // Lo que falle en una sentencia no impide probar las demás.
    for (let i = 4 + this.r.below(5); i > 0; i--) text += this.r.chance(0.8) ? `\ntry ${this.block(2)} catch (e) { log('!', show(e)); }` : '\n' + this.statement();
    return `${this.r.chance(0.3) ? '"use strict"; ' : ''}${text}\nlog(a, b, c, d, e);`;
  }
}

// ---------------------------------------------------------------------- la tanda

/** Lo que tienen a mano todos los programas. Se ejecuta en los dos motores. */
const PRELUDE = `
let fuel = 0, lines = 0;
const tick = () => fuel > 0 && fuel-- > 0;
const log = (...args) => { if (lines++ < 60) console.log(...args.map(self)); return args.length; };
const self = v => (v === globalThis ? '(global)' : v); // lo que hay en el objeto global de cada uno no viene al caso
const show = e => (e instanceof Error ? e.name + (WITH_MESSAGES ? ': ' + e.message : '') : e);
const structuredCloneish = v => { try { return JSON.parse(JSON.stringify(v) ?? 'null'); } catch (e) { return show(e); } };
// Un objeto que cuenta todo lo que le hacen.
const spy = target => new Proxy(target, new Proxy({}, { get: (_, trap) => (...args) => { log(trap, ...args.slice(1, 2).map(k => typeof k === 'symbol' || typeof k === 'string' ? String(k) : typeof k)); return Reflect[trap](...args); } }));
const run = async (index, source) => {
  console.log('@@@' + index); fuel = 300; lines = 0;
  try { new Function('log', 'tick', 'show', 'spy', 'self', 'structuredCloneish', source)(log, tick, show, spy, self, structuredCloneish); } catch (e) { log('!', show(e)); }
  for (let i = 0; i < 30; i++) await null;
  delete globalThis.leak;
};
(async () => { for (const [index, source] of PROGRAMS.entries()) await run(index, source); })();
`;

const programs = Array.from({ length: count }, (_, i) => new Generator(new Random(seed * 100003 + first + i)).program());
if (printOnly) {
  console.log(programs[0]);
  process.exit();
}
const correct = programs.map(source => { try { new Function(source); return source; } catch (e) { return `log(${JSON.stringify('no es correcto: ' + e.message)})`; } });
const folder = realpathSync(mkdtempSync(join(tmpdir(), 'faro-js-azar-'))), file = join(folder, 'tanda.js');
writeFileSync(file, `const PROGRAMS = ${JSON.stringify(correct)}, WITH_MESSAGES = ${withMessages};\nprocess.on('unhandledRejection', () => {});\n${PRELUDE}`.replace(/^process/m, 'globalThis.process?.on && process'));
// Lo que Node añade a las trazas de lo que se ejecuta tras una espera.
const TASKS = /\n *at process\.processTicksAndRejections \([^)]*\)/g;
const execute = (command, args) => { const { stdout, stderr, status, signal } = spawnSync(command, args, { cwd: root, encoding: 'utf8', maxBuffer: 1 << 28 }); return { stdout: stdout.replace(TASKS, ''), stderr: `${stderr}`, how: signal ?? status }; };
const node = execute(process.execPath, [file]);
const faro = execute('cargo', ['run', '-q', '-p', 'faro-js', '--example', 'faro-js', '--', file]);
rmSync(folder, { recursive: true });

const split = text => { const found = new Map(); for (const part of text.split('@@@').slice(1)) { const at = part.indexOf('\n'); found.set(Number(part.slice(0, at)), part.slice(at + 1)); } return found; };
const [expected, actual] = [split(node.stdout), split(faro.stdout)];
if (isShowing) {
  console.log(programs[0] + '\n\n--- node\n' + (expected.get(0) ?? node.stderr) + '\n--- faro\n' + (actual.get(0) ?? faro.stderr));
} else {
  let different = 0, incorrect = 0;
  for (const index of programs.keys()) {
    if (expected.get(index)?.startsWith('no es correcto')) incorrect++;
    if (expected.get(index) === actual.get(index)) continue;
    different++;
    const [a, b] = [(expected.get(index) ?? '(nada)').split('\n'), (actual.get(index) ?? '(nada)').split('\n')], at = a.findIndex((line, i) => line !== b[i]);
    console.log(`#${first + index} línea ${at + 1}\n  node ${(a[at] ?? '(fin)').slice(0, 200)}\n  faro ${(b[at] ?? '(fin)').slice(0, 200)}`);
  }
  console.log(`semilla ${seed}: ${count - different} de ${count} iguales${incorrect ? `; ${incorrect} no son programas correctos` : ''}`);
  for (const [name, results, end] of [['Node', expected, node], ['Faro', actual, faro]]) {
    if (results.size < count) console.log(`${name} acaba (${end.how}) tras ${results.size}: ${end.stderr.trim().split('\n').slice(0, 9).join(' | ').slice(0, 900)}`);
  }
}
