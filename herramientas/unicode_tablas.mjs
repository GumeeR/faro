#!/usr/bin/env node
// Genera crates/unicode/src/tables/*.rs: las propiedades de Unicode en tablas de dos niveles.
//
//   node herramientas/unicode_tablas.mjs
//
// Manda Node, que trae una versión de Unicode más nueva que la de macOS: de él salen todas las propiedades que enseña `\p{…}`, la
// normalización y las mayúsculas. Lo que no enseña (cortes, bidi, anchuras, plegados) sale de la ICU de macOS por medio de
// `unicode_icu.py`, y para los caracteres que esa aún no conoce se deduce de sus demás propiedades, como hacen los anexos de Unicode
// (UAX 14 §5.1, UAX 29 §3 y §4). No se descarga nada.
import { execFileSync } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));
const OUT = join(HERE, '../crates/unicode/src/tables');
const COUNT = 0x110000;
const icu = JSON.parse(execFileSync('python3', [join(HERE, 'unicode_icu.py')], { maxBuffer: 1 << 26 }));

const isSurrogate = (c) => c >= 0xd800 && c < 0xe000;
const text = (c) => String.fromCodePoint(c);
const points = (s) => Array.from(s, (x) => x.codePointAt(0));

// ------------------------------------------------------------------ lo que dice Node
// Los sustitutos van aparte: juntos en una cadena formarían parejas.
const ALL = (() => {
  const parts = [];
  for (let c = 0; c < COUNT; c++) if (!isSurrogate(c)) parts.push(text(c));
  return parts.join('');
})();

/** Llama a `visit(c)` con cada código que cumple `\p{name}`. */
function each(name, visit) {
  for (const { 0: run } of ALL.matchAll(new RegExp(`\\p{${name}}+`, 'gu'))) for (const x of run) visit(x.codePointAt(0));
  const one = new RegExp(`\\p{${name}}`, 'u');
  for (let c = 0xd800; c < 0xe000; c++) if (one.test(text(c))) visit(c);
}

const accepts = (name) => {
  try { return !!new RegExp(`\\p{${name}}`, 'u'); } catch { return false; }
};

const CATEGORIES = {
  Lu: ['UppercaseLetter', 'Uppercase_Letter'], Ll: ['LowercaseLetter', 'Lowercase_Letter'], Lt: ['TitlecaseLetter', 'Titlecase_Letter'],
  Lm: ['ModifierLetter', 'Modifier_Letter'], Lo: ['OtherLetter', 'Other_Letter'],
  Mn: ['NonspacingMark', 'Nonspacing_Mark'], Mc: ['SpacingMark', 'Spacing_Mark'], Me: ['EnclosingMark', 'Enclosing_Mark'],
  Nd: ['DecimalNumber', 'Decimal_Number', 'digit'], Nl: ['LetterNumber', 'Letter_Number'], No: ['OtherNumber', 'Other_Number'],
  Pc: ['ConnectorPunctuation', 'Connector_Punctuation'], Pd: ['DashPunctuation', 'Dash_Punctuation'],
  Ps: ['OpenPunctuation', 'Open_Punctuation'], Pe: ['ClosePunctuation', 'Close_Punctuation'],
  Pi: ['InitialPunctuation', 'Initial_Punctuation'], Pf: ['FinalPunctuation', 'Final_Punctuation'], Po: ['OtherPunctuation', 'Other_Punctuation'],
  Sm: ['MathSymbol', 'Math_Symbol'], Sc: ['CurrencySymbol', 'Currency_Symbol'], Sk: ['ModifierSymbol', 'Modifier_Symbol'], So: ['OtherSymbol', 'Other_Symbol'],
  Zs: ['SpaceSeparator', 'Space_Separator'], Zl: ['LineSeparator', 'Line_Separator'], Zp: ['ParagraphSeparator', 'Paragraph_Separator'],
  Cc: ['Control', 'Control', 'cntrl'], Cf: ['Format', 'Format'], Cs: ['Surrogate', 'Surrogate'], Co: ['PrivateUse', 'Private_Use'], Cn: ['Unassigned', 'Unassigned'],
};
const GROUPS = {
  L: ['Letter'], LC: ['Cased_Letter'], M: ['Mark', 'Combining_Mark'], N: ['Number'], P: ['Punctuation', 'punct'], S: ['Symbol'],
  Z: ['Separator'], C: ['Other'],
};
const categoryNames = Object.keys(CATEGORIES);
const category = new Uint8Array(COUNT);
categoryNames.forEach((name, i) => each(name, (c) => { category[c] = i; }));
const gc = (c) => categoryNames[category[c]];

// Dos escrituras de Unicode 18 que la ICU de macOS no conoce, y nombres antiguos que siguen valiendo.
const SCRIPT_NAMES = [...icu.scripts, ['Pcun', 'Proto_Cuneiform', ''], ['Seal', 'Seal', '']].filter(([short]) => accepts(`Script=${short}`));
SCRIPT_NAMES.sort((a, b) => (a[1] < b[1] ? -1 : 1));
const scriptIndex = new Map(SCRIPT_NAMES.map(([short], i) => [short, i]));
const script = new Uint8Array(COUNT);
SCRIPT_NAMES.forEach(([short], i) => each(`Script=${short}`, (c) => { script[c] = i; }));
const extensionsOf = Array.from({ length: COUNT }, () => null);
SCRIPT_NAMES.forEach(([short], i) => each(`Script_Extensions=${short}`, (c) => { (extensionsOf[c] ??= []).push(i); }));

const BINARY = {
  ASCII_Hex_Digit: 'AHex', Alphabetic: 'Alpha', Bidi_Control: 'Bidi_C', Bidi_Mirrored: 'Bidi_M', Case_Ignorable: 'CI', Cased: '',
  Changes_When_Casefolded: 'CWCF', Changes_When_Casemapped: 'CWCM', Changes_When_Lowercased: 'CWL', Changes_When_NFKC_Casefolded: 'CWKCF',
  Changes_When_Titlecased: 'CWT', Changes_When_Uppercased: 'CWU', Dash: '', Default_Ignorable_Code_Point: 'DI', Deprecated: 'Dep', Diacritic: 'Dia',
  Emoji: '', Emoji_Component: 'EComp', Emoji_Modifier: 'EMod', Emoji_Modifier_Base: 'EBase', Emoji_Presentation: 'EPres',
  Extended_Pictographic: 'ExtPict', Extender: 'Ext', Grapheme_Base: 'Gr_Base', Grapheme_Extend: 'Gr_Ext', Hex_Digit: 'Hex',
  IDS_Binary_Operator: 'IDSB', IDS_Trinary_Operator: 'IDST', ID_Continue: 'IDC', ID_Start: 'IDS', Ideographic: 'Ideo', Join_Control: 'Join_C',
  Logical_Order_Exception: 'LOE', Lowercase: 'Lower', Math: '', Noncharacter_Code_Point: 'NChar', Pattern_Syntax: 'Pat_Syn',
  Pattern_White_Space: 'Pat_WS', Quotation_Mark: 'QMark', Radical: '', Regional_Indicator: 'RI', Sentence_Terminal: 'STerm', Soft_Dotted: 'SD',
  Terminal_Punctuation: 'Term', Unified_Ideograph: 'UIdeo', Uppercase: 'Upper', Variation_Selector: 'VS', White_Space: 'space',
  XID_Continue: 'XIDC', XID_Start: 'XIDS',
};
const binaryNames = Object.keys(BINARY);
const flags = new Float64Array(COUNT); // Caben 52 bits; hay 50 propiedades.
binaryNames.forEach((name, i) => each(name, (c) => { flags[c] += 2 ** i; }));
const has = (c, name) => Math.floor(flags[c] / 2 ** binaryNames.indexOf(name)) % 2 === 1;

// ------------------------------------------------------------------ lo que dice la ICU de macOS
function expand(runs) {
  const out = new Array(COUNT);
  for (const [first, last, value] of runs) out.fill(value, first, last + 1);
  return out;
}
const { gc: oldGc, bc: bidi, ccc, ea: width, lb: line, gcb: grapheme, wb: word, bpt, incb, jt: joining } =
  Object.fromEntries(Object.entries(icu.enums).map(([k, v]) => [k, expand(v)]));

/** Clase de combinación: se compara con marcas que ya la tienen, viendo cuáles se le adelantan al normalizar. */
const probes = [];
for (let c = 0; c < COUNT; c++) if (ccc[c] && !probes.some((p) => ccc[p] === ccc[c])) probes.push(c);
probes.sort((a, b) => ccc[a] - ccc[b]);
function probeCombiningClass(c) {
  const mark = text(c);
  const jumps = (first, second) => ('a' + first + second).normalize('NFD') !== 'a' + first + second;
  const same = probes.filter((p) => !jumps(mark, text(p)) && !jumps(text(p), mark));
  // La que no se mueve con ninguna es de clase cero.
  return same.length === 1 ? ccc[same[0]] : 0;
}

/** Si es una consonante de las que se unen a la anterior, lo delata el corte en grafemas de Node. */
const graphemes = new Intl.Segmenter('en', { granularity: 'grapheme' });
const joinsConsonants = (c) => [...graphemes.segment('\u0915\u094d' + text(c))].length === 1;

let deduced = 0;
for (let c = 0; c < COUNT; c++) {
  if (oldGc[c] !== 'Cn' || gc(c) === 'Cn') continue;
  deduced++;
  const g = gc(c), mark = g[0] === 'M', rtl = bidi[c] === 'R' || bidi[c] === 'AL';
  if (mark) ccc[c] = probeCombiningClass(c);
  if (g === 'Mn' || g === 'Me' || g === 'Cf') joining[c] = 'T';
  if (g === 'Mn' || g === 'Me') bidi[c] = 'NSM';
  else if (!rtl) bidi[c] = g === 'Sc' ? 'ET' : g[0] === 'S' || g[0] === 'P' ? 'ON' : 'L';
  if (has(c, 'Emoji_Presentation')) width[c] = 'W';
  const wide = width[c] === 'W';
  line[c] = mark ? 'CM' : has(c, 'Emoji_Modifier_Base') ? 'EB' : wide || has(c, 'Ideographic') || has(c, 'Extended_Pictographic') ? 'ID'
    : g === 'Nd' ? 'NU' : g === 'Sc' ? 'PR' : 'AL';
  grapheme[c] = has(c, 'Grapheme_Extend') ? 'EX' : g === 'Mc' ? 'SM' : 'XX';
  word[c] = has(c, 'Grapheme_Extend') || mark ? 'Extend' : g === 'Nd' ? 'NU' : has(c, 'Alphabetic') && !has(c, 'Ideographic') ? 'LE' : 'XX';
  incb[c] = has(c, 'Grapheme_Extend') ? 'Extend' : grapheme[c] === 'XX' && joinsConsonants(c) ? 'Consonant' : 'None';
}

// Como en la ICU, los ideogramas van cada uno por su lado, las palabras coreanas no se juntan con letras ni números de otras escrituras, y las de las que no llevan espacios entre
// palabras (`SA`: tailandés, lao, jemer, birmano) quedan enteras, para que las parta quien tenga un diccionario.
for (let c = 0; c < COUNT; c++) {
  if (grapheme[c] === 'LV' || grapheme[c] === 'LVT') word[c] = 'Hangul';
  else if (word[c] === 'LE' && script[c] === scriptIndex.get('Hani')) word[c] = 'XX';
  else if (line[c] === 'SA' && word[c] === 'XX') word[c] = 'LE';
}

// ------------------------------------------------------------------ tablas de dos niveles
const hex = (n) => (n < 10 ? String(n) : '0x' + n.toString(16));

function wrap(items) {
  const lines = [];
  let current = '   ';
  for (const item of items) {
    if (current.length + item.length + 2 > 140) { lines.push(current); current = '   '; }
    current += ' ' + item + ',';
  }
  if (current.trim()) lines.push(current);
  return lines.join('\n');
}

const array = (name, type, items, doc) =>
  `/// ${doc}\npub(crate) static ${name}: [${type}; ${items.length}] = [\n${wrap(items)}\n];\n`;

/** Reparte los valores en bloques iguales y guarda cada bloque distinto una sola vez. Prueba varios tamaños y se queda con el menor. */
function trie(name, type, values, doc) {
  const unit = { u8: 1, u16: 2 }[type];
  let best = null;
  for (let shift = 3; shift <= 8; shift++) {
    const size = 1 << shift, blocks = new Map(), index = [], data = [];
    for (let start = 0; start < COUNT; start += size) {
      const block = Array.prototype.slice.call(values, start, start + size), key = block.join();
      if (!blocks.has(key)) { blocks.set(key, blocks.size); data.push(...block); }
      index.push(blocks.get(key));
    }
    const bytes = index.length * 2 + data.length * unit;
    if (!best || bytes < best.bytes) best = { shift, index, data, bytes };
  }
  sizes[name] = best.bytes;
  return `/// ${doc}\npub(crate) static ${name}: Trie<${type}> = Trie { shift: ${best.shift}, index: &${name}_INDEX, data: &${name}_DATA };\n`
    + `static ${name}_INDEX: [u16; ${best.index.length}] = [\n${wrap(best.index.map(String))}\n];\n`
    + `static ${name}_DATA: [${type}; ${best.data.length}] = [\n${wrap(best.data.map(String))}\n];\n`;
}
const sizes = {};

/** Numera los valores distintos, el más frecuente primero. */
function intern(keys) {
  const count = new Map();
  for (const k of keys) count.set(k, (count.get(k) ?? 0) + 1);
  const order = [...count.keys()].sort((a, b) => count.get(b) - count.get(a));
  const number = new Map(order.map((k, i) => [k, i]));
  return { order, values: keys.map((k) => number.get(k)) };
}

function write(file, body) {
  const head = `// Archivo generado por herramientas/unicode_tablas.mjs con los datos de Unicode ${process.versions.unicode}. No se edita a mano.\n\n`;
  writeFileSync(join(OUT, file), head + body);
}
mkdirSync(OUT, { recursive: true });
const range = Array.from({ length: COUNT }, (_, c) => c);
const camel = (name) => name.replace(/(^|_)(\w)/g, (_, __, x) => x.toUpperCase());

// ------------------------------------------------------------------ general.rs
{
  const sets = intern(range.map((c) => (extensionsOf[c].length === 1 && extensionsOf[c][0] === script[c] ? '' : extensionsOf[c].join())));
  if (sets.order[0] !== '') throw new Error('lo normal es no tener extensiones');
  const records = intern(range.map((c) => [category[c], script[c], sets.values[c], flags[c]].join(' ')));
  const doc = (name) => `/// \`${name}\``;
  write('general.rs', `use super::{Record, Trie};

/// Categoría general de un carácter.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Category {
${categoryNames.map((n) => `    ${doc(n)}\n    ${CATEGORIES[n][0]},`).join('\n')}
}

/// Escritura a la que pertenece un carácter.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
#[repr(u8)]
pub enum Script {
${SCRIPT_NAMES.map(([short, long]) => `    ${doc(short)}\n    ${camel(long)},`).join('\n')}
}

/// Todas las escrituras, por orden de declaración.
pub(crate) const SCRIPTS: [Script; ${SCRIPT_NAMES.length}] = [\n${wrap(SCRIPT_NAMES.map(([, long]) => 'Script::' + camel(long)))}\n];

/// Código ISO 15924 de cada escritura, por orden de declaración.
pub(crate) const SCRIPT_CODES: [&str; ${SCRIPT_NAMES.length}] = [\n${wrap(SCRIPT_NAMES.map(([short]) => JSON.stringify(short)))}\n];

/// Propiedad de sí o no.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Property {
${binaryNames.map((n) => `    ${doc(n)}\n    ${camel(n)},`).join('\n')}
}

/// Todas las propiedades de sí o no, por orden de declaración.
pub(crate) const PROPERTIES: [Property; ${binaryNames.length}] = [\n${wrap(binaryNames.map((n) => 'Property::' + camel(n)))}\n];

/// Conjuntos de escrituras de los caracteres que se usan en varias. El primero, vacío, es el de los que solo tienen la suya.
pub(crate) static EXTENSIONS: [&[Script]; ${sets.order.length}] = [
${sets.order.map((k) => `    &[${k && k.split(',').map((i) => 'Script::' + camel(SCRIPT_NAMES[i][1])).join(', ')}],`).join('\n')}
];

/// Combinaciones distintas de categoría, escritura, extensiones y propiedades.
pub(crate) static RECORDS: [Record; ${records.order.length}] = [
${records.order.map((k) => { const [g, s, x, f] = k.split(' ').map(Number); return `    Record { category: Category::${CATEGORIES[categoryNames[g]][0]}, script: Script::${camel(SCRIPT_NAMES[s][1])}, extensions: ${x}, properties: 0x${f.toString(16)} },`; }).join('\n')}
];

${trie('GENERAL', 'u16', records.values, 'Qué registro de [`RECORDS`] tiene cada carácter.')}`);
  sizes.RECORDS = records.order.length * 16;
}

// ------------------------------------------------------------------ names.rs
{
  const sorted = (pairs) => pairs.sort((a, b) => (a[0] < b[0] ? -1 : 1)).map(([n, v]) => `(${JSON.stringify(n)}, ${v})`);
  const unique = (pairs) => [...new Map(pairs.filter(([n]) => n))];
  const mask = (short) => categoryNames.reduce((m, n, i) => (n === short || (short === 'LC' ? /^L[ult]$/.test(n) : n[0] === short) ? m + 2 ** i : m), 0);
  const categories = [
    ...categoryNames.flatMap((n) => [n, ...CATEGORIES[n].slice(1)].map((x) => [x, hex(mask(n))])),
    ...Object.entries(GROUPS).flatMap(([n, more]) => [n, ...more].map((x) => [x, hex(mask(n))])),
  ];
  const scripts = SCRIPT_NAMES.flatMap(([short, long, old]) => [short, long, old].filter(Boolean).map((x) => [x, 'Script::' + camel(long)]));
  for (const [name] of categories) if (!accepts(name)) throw new Error('Node no admite la categoría ' + name);
  for (const [name] of scripts) if (!accepts('Script=' + name)) throw new Error('Node no admite la escritura ' + name);
  const binary = binaryNames.flatMap((n) => [n, BINARY[n]].filter(Boolean).map((x) => [x, 'Property::' + camel(n)]));
  for (const [name] of binary) if (!accepts(name)) throw new Error('Node no admite la propiedad ' + name);
  const table = (name, type, pairs, doc) => array(name, `(&str, ${type})`, sorted(unique(pairs)), doc);
  write('names.rs', `use super::{Property, Script};

${table('CATEGORY_NAMES', 'u32', categories, 'Nombres de las categorías y de sus grupos, en orden, con un bit por cada categoría que abarcan.')}
${table('SCRIPT_NAMES', 'Script', scripts, 'Nombres de las escrituras, en orden.')}
${table('PROPERTY_NAMES', 'Property', binary, 'Nombres de las propiedades de sí o no, en orden.')}`);
}

// ------------------------------------------------------------------ segment.rs
{
  const LINE = {
    XX: 'AL', AI: 'AL', SG: 'AL', AL: 'AL', // LB1. `SA` se decide por la categoría, y `CJ`, según lo estricto que se pida.
  };
  const lineClass = (c) => (line[c] === 'SA' ? (/^M[nc]$/.test(gc(c)) ? 'CM' : 'SA') : (LINE[line[c]] ?? line[c]));
  const enumeration = (name, doc, values) => `/// ${doc}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ${name} {
${values.map((v) => `    ${v},`).join('\n')}
}
`;
  const GRAPHEME = { XX: 'Other', CN: 'Control', CR: 'Cr', EX: 'Extend', L: 'L', LF: 'Lf', LV: 'Lv', LVT: 'Lvt', T: 'T', V: 'V', SM: 'SpacingMark', PP: 'Prepend', RI: 'RegionalIndicator', ZWJ: 'Zwj' };
  const WORD = { XX: 'Other', LE: 'Letter', FO: 'Format', KA: 'Katakana', ML: 'MidLetter', MN: 'MidNum', NU: 'Numeric', EX: 'ExtendNumLet', CR: 'Cr', Extend: 'Extend', LF: 'Lf', MB: 'MidNumLet', NL: 'Newline', RI: 'RegionalIndicator', HL: 'HebrewLetter', SQ: 'SingleQuote', DQ: 'DoubleQuote', ZWJ: 'Zwj', WSegSpace: 'Space', Hangul: 'Hangul' };
  const lines = [...new Set(range.map(lineClass))].sort();
  const title = (n) => n[0] + n.slice(1).toLowerCase();
  const records = intern(range.map((c) => {
    const quote = gc(c) === 'Pi' ? 'QuoteSide::Opening' : gc(c) === 'Pf' ? 'QuoteSide::Closing' : 'QuoteSide::None';
    // Los caracteres sin asignar que Unicode reserva para emoji: tras ellos no se separa un tono de piel (LB30b).
    const future = has(c, 'Extended_Pictographic') && gc(c) === 'Cn';
    const wide = /^[FWH]$/.test(width[c]);
    return `line: Line::${title(lineClass(c))}, grapheme: Grapheme::${GRAPHEME[grapheme[c]]}, word: Word::${WORD[word[c]]}, conjunct: Conjunct::${incb[c]}, `
      + `width: Width::${{ A: 'Ambiguous', F: 'Fullwidth', H: 'Halfwidth', N: 'Neutral', Na: 'Narrow', W: 'Wide' }[width[c]]}, `
      + `is_east_asian: ${wide}, quote: ${line[c] === 'QU' ? quote : 'QuoteSide::None'}, is_future_emoji: ${future}, is_pictographic: ${has(c, 'Extended_Pictographic')}`;
  }));
  write('segment.rs', `use super::{QuoteSide, Segment, Trie};

${enumeration('Line', 'Clase de corte de línea (UAX 14), con la regla LB1 ya aplicada salvo para `Sa` y `Cj`.', lines.map(title))}
${enumeration('Grapheme', 'Clase para partir en grafemas (UAX 29, tabla 2).', Object.values(GRAPHEME))}
${enumeration('Word', 'Clase para partir en palabras (UAX 29, tabla 3).', Object.values(WORD))}
${enumeration('Conjunct', 'Papel en un grupo de consonantes de las escrituras índicas (`Indic_Conjunct_Break`).', ['None', 'Consonant', 'Extend', 'Linker'])}
/// Anchura asiática (UAX 11).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Width {
    /// \`A\`: ancha solo entre texto asiático.
    Ambiguous,
    /// \`F\`: versión ancha de un carácter estrecho.
    Fullwidth,
    /// \`H\`: versión estrecha de un carácter ancho.
    Halfwidth,
    /// \`N\`: no se usa en textos asiáticos.
    Neutral,
    /// \`Na\`: estrecha.
    Narrow,
    /// \`W\`: ancha.
    Wide,
}

/// Combinaciones distintas de clases.
pub(crate) static SEGMENTS: [Segment; ${records.order.length}] = [
${records.order.map((k) => `    Segment { ${k} },`).join('\n')}
];

${trie('SEGMENT', records.order.length > 256 ? 'u16' : 'u8', records.values, 'Qué registro de [`SEGMENTS`] tiene cada carácter.')}`);
  sizes.SEGMENTS = records.order.length * 9;
}

// ------------------------------------------------------------------ bidi.rs
{
  const CLASSES = {
    L: 'Left', R: 'Right', AL: 'ArabicLetter', EN: 'EuropeanNumber', ES: 'EuropeanSeparator', ET: 'EuropeanTerminator', AN: 'ArabicNumber',
    CS: 'CommonSeparator', NSM: 'NonspacingMark', BN: 'BoundaryNeutral', B: 'ParagraphSeparator', S: 'SegmentSeparator', WS: 'WhiteSpace',
    ON: 'OtherNeutral', LRE: 'LeftToRightEmbedding', LRO: 'LeftToRightOverride', RLE: 'RightToLeftEmbedding', RLO: 'RightToLeftOverride',
    PDF: 'PopDirectionalFormat', LRI: 'LeftToRightIsolate', RLI: 'RightToLeftIsolate', FSI: 'FirstStrongIsolate', PDI: 'PopDirectionalIsolate',
  };
  const JOINING = { U: 'NonJoining', D: 'Dual', R: 'Right', L: 'Left', C: 'Causing', T: 'Transparent' };
  const names = Object.keys(CLASSES);
  const pairs = (list) => list.map(([a, b]) => `(${hex(a)}, ${hex(b)})`);
  // U+2329 y U+232A equivalen a U+3008 y U+3009, y en la regla N0 cierran y abren unos con otros (UAX 9, BD16).
  const canonical = (c) => points(text(c).normalize('NFC'))[0];
  const brackets = icu.bracket.map(([c, pair]) => `(${hex(c)}, ${hex(Math.min(canonical(c), canonical(pair)))}, ${bpt[c] === 'o'})`);
  write('bidi.rs', `use super::Trie;

/// Clase bidireccional (UAX 9, tabla 4).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum BidiClass {
${names.map((n) => `    /// \`${n}\`\n    ${CLASSES[n]},`).join('\n')}
}

/// Todas las clases, por orden de declaración.
pub(crate) const BIDI_CLASSES: [BidiClass; ${names.length}] = [\n${wrap(names.map((n) => 'BidiClass::' + CLASSES[n]))}\n];

/// Cómo se une una letra a sus vecinas en las escrituras cursivas (\`Joining_Type\`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum JoiningType {
    /// \`U\`: no se une.
    NonJoining,
    /// \`D\`: por los dos lados.
    Dual,
    /// \`R\`: solo con la que tiene delante en el texto.
    Right,
    /// \`L\`: solo con la que tiene detrás.
    Left,
    /// \`C\`: hace que se unan las demás.
    Causing,
    /// \`T\`: las demás se unen como si no estuviera.
    Transparent,
}

/// Todos los modos de unirse, por orden de declaración.
pub(crate) const JOINING_TYPES: [JoiningType; 6] = [\n${wrap(Object.values(JOINING).map((n) => 'JoiningType::' + n))}\n];

${array('MIRRORS', '(u32, u32)', pairs(icu.mirror), 'Caracteres que en un texto de derecha a izquierda se dibujan con otro, y cuál es.')}
${array('BRACKETS', '(u32, u32, bool)', brackets, 'Paréntesis y similares, con un código común a los dos de la pareja y si es el que abre.')}
${trie('BIDI', 'u8', bidi.map((n, c) => names.indexOf(n) + 32 * Object.keys(JOINING).indexOf(joining[c])), 'De cada carácter, su posición en [`BIDI_CLASSES`] y, desde el sexto bit, en [`JOINING_TYPES`].')}`);
  sizes.MIRRORS = icu.mirror.length * 8 + brackets.length * 12;
}

// ------------------------------------------------------------------ normalization.rs
{
  const isHangul = (c) => c >= 0xac00 && c < 0xd7a4;
  const pool = [0], places = new Map([['', 0]]);
  /** Guarda una cadena en el almacén común, con su longitud delante, y dice dónde ha quedado. */
  const store = (list) => {
    const key = list.join();
    if (!places.has(key)) { places.set(key, pool.length); pool.push(list.length, ...list); }
    return places.get(key);
  };
  const form = (c, name) => (isSurrogate(c) || isHangul(c) ? text(c) : text(c).normalize(name));
  const pairs = [], seconds = new Set();
  for (const c of range) {
    if (isSurrogate(c) || isHangul(c)) continue;
    const parts = points(form(c, 'NFD'));
    if (parts.length < 2 || form(c, 'NFC') !== text(c)) continue;
    const first = points(String.fromCodePoint(...parts.slice(0, -1)).normalize('NFC'));
    if (first.length !== 1) throw new Error('composición imposible: ' + hex(c));
    pairs.push([first[0], parts.at(-1), c]);
    seconds.add(parts.at(-1));
  }
  // El segundo de una sílaba coreana también se une al anterior, aunque eso se calcula sin tabla.
  for (let c = 0x1161; c <= 0x1175; c++) seconds.add(c);
  for (let c = 0x11a8; c <= 0x11c2; c++) seconds.add(c);
  pairs.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  const records = intern(range.map((c) => {
    const [d, kd, comp, kcomp] = ['NFD', 'NFKD', 'NFC', 'NFKC'].map((n) => form(c, n));
    const canonical = d === text(c) ? 0 : store(points(d)), compatible = kd === text(c) ? 0 : store(points(kd));
    const stable = (x) => x === text(c) && !seconds.has(c) && !ccc[c];
    return `combining: ${ccc[c]}, canonical: ${canonical}, compatible: ${compatible}, nfc_inert: ${stable(comp)}, nfkc_inert: ${stable(kcomp)}`;
  }));
  if (pool.length > 0xffff) throw new Error('el almacén no cabe en u16');
  write('normalization.rs', `use super::{Normalization, Trie};

/// Descomposiciones completas, cada una con su longitud delante. La de la posición cero, vacía, significa que no cambia.
pub(crate) static DECOMPOSITIONS: [u32; ${pool.length}] = [\n${wrap(pool.map(hex))}\n];

${array('COMPOSITIONS', '(u32, u32, u32)', pairs.map((p) => `(${p.map(hex).join(', ')})`), 'Parejas que se componen y su resultado, en orden. No están las sílabas coreanas, que se calculan.')}
/// Combinaciones distintas de clase de combinación y descomposiciones.
pub(crate) static NORMALIZATIONS: [Normalization; ${records.order.length}] = [
${records.order.map((k) => `    Normalization { ${k} },`).join('\n')}
];

${trie('NORMALIZATION', 'u16', records.values, 'Qué registro de [`NORMALIZATIONS`] tiene cada carácter.')}`);
  sizes.NORMALIZATIONS = records.order.length * 8 + pool.length * 4 + pairs.length * 12;
}

// ------------------------------------------------------------------ case.rs
{
  const map = (list) => new Map(list);
  const [upper, lower, title, fold, fullFold, fullTitle] = ['upper', 'lower', 'title', 'fold', 'fullFold', 'fullTitle'].map((k) => map(icu[k]));
  for (const c of range) {
    if (isSurrogate(c) || oldGc[c] !== 'Cn') continue;
    const up = points(text(c).toUpperCase()), low = points(text(c).toLowerCase());
    if (up.length === 1 && up[0] !== c) { upper.set(c, up[0]); title.set(c, up[0]); fullTitle.set(c, up); }
    if (low.length === 1 && low[0] !== c) { lower.set(c, low[0]); fold.set(c, low[0]); fullFold.set(c, low); }
  }
  // Las que crecen al pasar a mayúsculas (`ß` → `SS`).
  const pool = [0], places = new Map([['', 0]]);
  const store = (list, simple) => {
    if (list.length === 1 && list[0] === simple) return 0;
    const key = list.join();
    if (!places.has(key)) { places.set(key, pool.length); pool.push(list.length, ...list); }
    return places.get(key);
  };
  const records = intern(range.map((c) => {
    if (isSurrogate(c)) return 'upper: 0, lower: 0, title: 0, fold: 0, full_upper: 0, full_lower: 0, full_title: 0, full_fold: 0';
    const up = points(text(c).toUpperCase()), low = points(text(c).toLowerCase());
    const simple = [upper, lower, title, fold].map((m) => m.get(c) ?? c);
    // Entre palabras, `Σ` pasa a `σ`; al final sería `ς`, y eso lo decide el contexto.
    const full = [store(up, simple[0]), store(c === 0x3a3 ? [0x3c3] : low, simple[1]), store(fullTitle.get(c) ?? [c], simple[2]), store(fullFold.get(c) ?? [c], simple[3])];
    return `upper: ${simple[0] - c}, lower: ${simple[1] - c}, title: ${simple[2] - c}, fold: ${simple[3] - c}, `
      + `full_upper: ${full[0]}, full_lower: ${full[1]}, full_title: ${full[2]}, full_fold: ${full[3]}`;
  }));
  // Para comparar sin distinguir mayúsculas hay que ir también del plegado a todas las letras que llegan a él.
  const folds = new Map();
  for (const [c, f] of fold) folds.set(f, [...(folds.get(f) ?? []), c]);
  const unfold = [...folds].flatMap(([f, list]) => list.map((c) => [f, c])).sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  write('case.rs', `use super::{Case, Trie};

/// Transformaciones que dan varias letras, cada una con su longitud delante. La posición cero significa que basta con la simple.
pub(crate) static EXPANSIONS: [u32; ${pool.length}] = [\n${wrap(pool.map(hex))}\n];

${array('UNFOLDS', '(u32, u32)', unfold.map((p) => `(${p.map(hex).join(', ')})`), 'El plegado simple al revés: cada plegado con cada una de las letras que acaban en él, en orden.')}
/// Combinaciones distintas de transformaciones. Las simples son la distancia hasta la otra letra.
pub(crate) static CASES: [Case; ${records.order.length}] = [
${records.order.map((k) => `    Case { ${k} },`).join('\n')}
];

${trie('CASE', records.order.length > 256 ? 'u16' : 'u8', records.values, 'Qué registro de [`CASES`] tiene cada carácter.')}`);
  sizes.CASES = records.order.length * 24 + pool.length * 4 + unfold.length * 8;
}

// ------------------------------------------------------------------ emoji.rs
{
  const kinds = ['Emoji_Keycap_Sequence', 'RGI_Emoji_Modifier_Sequence', 'RGI_Emoji_Flag_Sequence', 'RGI_Emoji_Tag_Sequence', 'RGI_Emoji_ZWJ_Sequence', 'Basic_Emoji'];
  const known = new Map(icu.sequences.map((s) => [String.fromCodePoint(...s), s]));
  for (const c of range) {
    if (!has(c, 'Emoji')) continue;
    for (const tail of ['\ufe0f', ...'🏻🏼🏽🏾🏿']) if (/^\p{RGI_Emoji}$/v.test(text(c) + tail)) known.set(text(c) + tail, points(text(c) + tail));
  }
  const lists = kinds.map((kind) => {
    const test = new RegExp(`^\\p{${kind}}$`, 'v');
    return [...known.keys()].filter((s) => test.test(s)).sort();
  });
  const total = new Set(lists.flat()).size;
  if (total !== [...known.keys()].filter((s) => /^\p{RGI_Emoji}$/v.test(s)).length) throw new Error('hay secuencias sin clasificar');
  const literal = (s) => '"' + points(s).map((c) => (c < 0x80 ? text(c) : `\\u{${c.toString(16)}}`)).join('') + '"';
  const singles = range.filter((c) => !isSurrogate(c) && /^\p{Basic_Emoji}$/v.test(text(c)));
  const spans = [];
  for (const c of singles) if (spans.length && spans.at(-1)[1] === c - 1) spans.at(-1)[1] = c; else spans.push([c, c]);
  write('emoji.rs', `${kinds.map((kind, i) => `/// Cadenas de \`${kind}\`, en orden.\npub(crate) static ${kind.toUpperCase()}: [&str; ${lists[i].length}] = [\n${wrap(lists[i].map(literal))}\n];\n`).join('\n')}
${array('BASIC_EMOJI_SINGLES', '(u32, u32)', spans.map((p) => `(${p.map(hex).join(', ')})`), 'Tramos de caracteres que por sí solos son `Basic_Emoji`.')}`);
  sizes.EMOJI = lists.flat().reduce((n, s) => n + 16 + Buffer.byteLength(s), 0);
}

// ------------------------------------------------------------------ collation.rs
{
  // El orden sale de comparar unos caracteres con otros. A partir de U+3400 casi todo son ideogramas y escrituras antiguas, que se
  // ordenan por su código sin necesidad de tabla.
  const LIMIT = 0x3400;
  const [base, accent, variant] = ['base', 'accent', 'variant'].map((sensitivity) => new Intl.Collator('es', { sensitivity }).compare);
  const marks = [], letters = [];
  const EXPANSIONS = { Æ: 'AE', æ: 'ae', Œ: 'OE', œ: 'oe', ß: 'ss', ẞ: 'SS' };
  for (let c = 0; c < LIMIT; c++) {
    const x = text(c), parts = x.normalize('NFD');
    if (gc(c) === 'Cn' || (parts !== x && points(parts).length !== 2)) continue;
    if (parts !== x) {
      // Las que llevan marca y aun así son otra letra: `ñ`, `й`.
      if (base(x, text(points(parts)[0])) !== 0 && base(points(parts).slice(1).map(text).join(''), '') === 0) letters.push(x);
      continue;
    }
    if (base(x, '') === 0) { if (accent('a' + x, 'a') !== 0) marks.push(x); continue; }
    if (EXPANSIONS[x] || (x.normalize('NFKD') !== x && base(x, x.normalize('NFKD')) === 0)) continue;
    letters.push(x);
  }
  const byCode = (a, b) => a.codePointAt(0) - b.codePointAt(0);
  marks.sort((a, b) => accent('a' + a, 'a' + b) || byCode(a, b));
  letters.sort((a, b) => base(a, b) || accent(a, b) || variant(a, b) || byCode(a, b));
  const markWeight = new Map();
  let next = 0;
  for (const [i, m] of marks.entries()) { if (!i || accent('a' + marks[i - 1], 'a' + m) !== 0) next++; markWeight.set(m, next); }
  const primary = new Uint16Array(COUNT), details = [], contractions = [];
  let rank = 0, first = '', firstDigit = 0, firstCurrency = 0;
  letters.forEach((x, i) => {
    if (!i || base(letters[i - 1], x) !== 0) { rank++; first = x; }
    if (x === '0') firstDigit = rank;
    if (!firstCurrency && gc(x.codePointAt(0)) === 'Sc') firstCurrency = rank;
    // Una letra con un trazo (`đ`) equivale a la letra y una marca.
    const mark = accent(first, x) === 0 ? 0 : markWeight.get(marks.find((m) => accent(first + m, x) === 0)) ?? next + 1;
    const same = letters.slice(0, i).filter((y) => base(x, y) === 0 && accent(x, y) === 0);
    const size = new Set(same.map((y) => same.findIndex((z) => variant(y, z) === 0))).size;
    const tertiary = same.length && variant(same.at(-1), x) === 0 ? size - 1 : size;
    const parts = points(x.normalize('NFD'));
    if (parts.length === 2) contractions.push([...parts, rank, tertiary]);
    else {
      primary[x.codePointAt(0)] = rank;
      if (mark || tertiary) details.push([x.codePointAt(0), mark, tertiary]);
    }
  });
  for (const [m, weight] of markWeight) details.push([m.codePointAt(0), weight, 0]);
  const tuple = (list) => list.sort((a, b) => a[0] - b[0] || a[1] - b[1]).map((r) => `(${r.map(hex).join(', ')})`);
  write('collation.rs', `use super::Trie;

/// Puesto de la primera moneda: lo que va antes son espacios y signos.
pub(crate) const FIRST_CURRENCY: u16 = ${firstCurrency};

/// Puesto del cero.
pub(crate) const FIRST_DIGIT: u16 = ${firstDigit};

${array('ACCENTS', '(u16, u16, u8)', tuple(details), 'Acento de una marca o de una letra que ya lo incluye, y desempate por mayúsculas y otras variantes. No están los ceros.')}
${array('CONTRACTIONS', '(u16, u16, u16, u8)', tuple(contractions), 'Letras que con una marca son otra: las dos, el puesto que ocupan y el desempate.')}
${array('LIGATURES', '(u16, &str)', Object.entries(EXPANSIONS).sort((a, b) => byCode(a[0], b[0])).map(([x, y]) => `(${hex(x.codePointAt(0))}, "${y}")`), 'Letras dobles que se ordenan como las dos que las forman, y que no se descomponen al normalizar.')}
${trie('PRIMARY', 'u16', primary, 'Puesto de cada letra en el orden alfabético, sin acentos ni mayúsculas. Cero si no lo tiene.')}`);
  sizes.COLLATION = details.length * 6 + contractions.length * 8;
}

const total = Object.values(sizes).reduce((a, b) => a + b, 0);
console.log(sizes, `en total ${Math.round(total / 1024)} KB; ${deduced} caracteres con propiedades deducidas`);
