#!/usr/bin/env node
// Genera los datos de crates/unicode/tests/datos/ que salen de Node: propiedades, grafemas, palabras, normalización y mayúsculas.
//
//   node herramientas/unicode_casos.mjs
import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const OUT = join(dirname(fileURLToPath(import.meta.url)), '../crates/unicode/tests/datos');
mkdirSync(OUT, { recursive: true });
const COUNT = 0x110000;
const isSurrogate = (c) => c >= 0xd800 && c < 0xe000;
const text = (c) => String.fromCodePoint(c);
const write = (name, rows) => writeFileSync(join(OUT, name + '.json'), '[\n' + rows.map((r) => JSON.stringify(r)).join(',\n') + '\n]\n');

// Azar con semilla: los datos solo cambian si cambia el guion.
let seed = 20261229;
const random = () => { seed = (seed + 0x6d2b79f5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 2 ** 32; };
const below = (n) => Math.floor(random() * n);
const pick = (list) => list[below(list.length)];

/** Valor de `probe(c)` para todos los caracteres, en tramos `[primero, último, valor]`. */
function runs(probe) {
  const out = [];
  for (let c = 0; c < COUNT; c++) {
    if (isSurrogate(c)) continue;
    const value = probe(text(c)), last = out.at(-1);
    if (last && last[2] === value && last[1] === c - 1) last[1] = c; else out.push([c, c, value]);
  }
  return out;
}

// ------------------------------------------------------------------ propiedades: de cada conjunto, cuántos tramos y una suma FNV-1a de ellos
{
  const names = ['Any', 'ASCII', 'Assigned'];
  const files = { names: [] };
  const tryName = (name) => { try { new RegExp(`\\p{${name}}`, 'u'); return true; } catch { return false; } };
  const { default: fs } = await import('node:fs');
  const table = fs.readFileSync(join(OUT, '../../src/tables/names.rs'), 'utf8');
  const section = (constant) => [...table.split(`static ${constant}`)[1].split('];')[0].matchAll(/\("(\w+)"/g)].map((m) => m[1]);
  names.push(...section('PROPERTY_NAMES'), ...section('CATEGORY_NAMES'));
  for (const s of section('SCRIPT_NAMES')) names.push('Script=' + s, 'Script_Extensions=' + s);
  let all = '';
  for (let c = 0; c < COUNT; c++) if (!isSurrogate(c)) all += text(c);
  const rows = [];
  for (const name of names) {
    if (!tryName(name)) throw new Error(name);
    const one = new RegExp(`\\p{${name}}`, 'u'), spans = [];
    const add = (a, b) => { if (spans.length && spans.at(-1)[1] === a - 1) spans.at(-1)[1] = b; else spans.push([a, b]); };
    const before = [], after = [];
    for (const { 0: run } of all.matchAll(new RegExp(`\\p{${name}}+`, 'gu'))) {
      // Un tramo del texto puede tener saltos en el código donde faltan los sustitutos.
      let start = run.codePointAt(0), last = start - 1;
      for (const x of run) { const c = x.codePointAt(0); if (c !== last + 1) { (start < 0xd800 ? before : after).push([start, last]); start = c; } last = c; }
      (start < 0xd800 ? before : after).push([start, last]);
    }
    before.forEach(([a, b]) => add(a, b));
    for (let c = 0xd800; c < 0xe000; c++) if (one.test(text(c))) add(c, c);
    after.forEach(([a, b]) => add(a, b));
    let hash = 0x811c9dc5;
    for (const n of spans.flat()) for (let k = 0; k < 24; k += 8) hash = Math.imul(hash ^ ((n >> k) & 255), 0x01000193) >>> 0;
    rows.push([name, spans.length, hash]);
  }
  write('propiedades', rows);
}

// ------------------------------------------------------------------ cortes: cada carácter entre otros que los ponen a prueba
const segmenter = (granularity) => new Intl.Segmenter('en', { granularity });
const breaks = (tool, s) => [...tool.segment(s)].map((x) => x.index).slice(1);
/** Un bit por cada plantilla y hueco: si ahí se corta. */
function signature(tool, templates) {
  return (x) => {
    let bits = 0;
    for (const [before, after] of templates) {
      const set = new Set(breaks(tool, before + x + after));
      bits = bits * 4 + (before && set.has(before.length) ? 2 : 0) + (after && set.has(before.length + x.length) ? 1 : 0);
    }
    return bits;
  };
}
const GRAPHEME_TEMPLATES = [['a', 'a'], ['क\u094d', '\u094dक'], ['😀\u200d', '\u200d😀'], ['\u1100', '\u1161'], ['\uac00', '\u11a8'], ['\r', '\n'], ['🇪', '🇸'], ['\u0600', '\u0300']];
const WORD_TEMPLATES = [['a', 'a'], ['1', '1'], ['א', 'א'], ['_', '_'], ['ア', 'ア'], [' ', ' '], ['a\u200d', '\u0301a'], ['a.', '.a'], ['1,', ',1'], ['🇪', '🇸']];
{
  const graphemes = segmenter('grapheme'), words = segmenter('word');
  const isWord = (x) => +[...words.segment(x)][0].isWordLike;
  const word = signature(words, WORD_TEMPLATES);
  write('grafemas-caracteres', runs(signature(graphemes, GRAPHEME_TEMPLATES)));
  write('palabras-caracteres', runs((x) => word(x) * 2 + isWord(x)));

  const POOL = [...'aZñ1 .,:;\'"_-!א״׳۱ア漢ひ한ᄀ각가\r\n\t\u0085\u2028', '\u0301', '\u0308', '\u200d', '\u200b', '\ufe0f', '\u00ad', '\u0600', '\u0903', 'क', 'ष', '\u094d',
    'ক', '\u09cd', 'ക', '\u0d4d', '\u1100', '\u1161', '\u11a8', '😀', '👩', '❤', '🏽', '🇪', '🇸', '🇫', '\u20e3', '#', '©', '\u00b7', '\u2019', '\u3000', '\u2003', '\u200e', '\u0e33', 'ก', 'ö', 'ß', '٫', '€'];
  const strings = Array.from({ length: 6000 }, () => Array.from({ length: 2 + below(14) }, () => pick(POOL)).join(''));
  const real = ['El señor O\'Brien pagó 3.141,59 € (IVA incl.) el 29/12/2026 a las 10:30.', 'https://ejemplo.es/a_b?c=d&e=%20f', 'foo_bar2.baz user@example.com C++ 100%',
    'नमस्ते दुनिया क्षत्रिय', 'שלום עולם צה"ל', 'مرحبا بالعالم ٣٫١٤', '안녕하세요 세계', '👨‍👩‍👧‍👦👍🏽🏳️‍🌈🇪🇸🇫🇷1️⃣', 'ｶﾞｷﾞ カタカナ', 'Ελλάδα Αθήνα', 'l\u2019été d\'hiver aujourd\'hui'];
  write('grafemas', [...real, ...strings].map((s) => [s, breaks(graphemes, s)]));
  // Node corta las escrituras sin espacios con un diccionario que aquí no hay, y con él una sílaba coreana con marcas no es una palabra.
  // Tampoco lo es para él lo que acaba en `_` con una marca, pero solo por cómo están escritas sus reglas.
  const dictionary = /[\p{sc=Han}\p{sc=Hira}\p{sc=Kana}\p{sc=Thai}\p{sc=Laoo}\p{sc=Khmr}\p{sc=Mymr}]|[_\uac00-\ud7a3][\p{M}\p{Cf}\u{1f3fb}-\u{1f3ff}]/u;
  write('palabras', [...real, ...strings].filter((s) => !dictionary.test(s)).map((s) => [s, breaks(words, s), [...words.segment(s)].map((x) => +x.isWordLike).join('')]));
}

// ------------------------------------------------------------------ normalización: lo que cambia cada carácter, y secuencias de marcas
{
  const FORMS = ['NFC', 'NFD', 'NFKC', 'NFKD'];
  const rows = [], marks = [], letters = [];
  for (let c = 0; c < COUNT; c++) {
    if (isSurrogate(c) || (c >= 0xac00 && c < 0xd7a4 && c % 97)) continue;
    const forms = FORMS.map((f) => text(c).normalize(f));
    if (forms.some((f) => f !== text(c))) { rows.push([text(c), ...forms]); if (/\p{L}/u.test(text(c))) letters.push(text(c)); }
    if (/\p{M}/u.test(text(c))) marks.push(text(c));
  }
  write('normalizar', rows);
  // Con cada marca delante y detrás de otras de clases distintas se ve su clase de combinación.
  const others = ['\u0327', '\u0345', '\u0300', '\u031b', '\u05b0', '\u0334', '\u094d', '\u3099', '\u302a', '\u0360'];
  const bits = (x) => others.reduce((n, o) => n * 4 + (('a' + x + o).normalize('NFD') !== 'a' + x + o ? 1 : 0) + (('a' + o + x).normalize('NFD') !== 'a' + o + x ? 2 : 0), 0);
  write('normalizar-orden', runs((x) => (/\p{M}/u.test(x) ? bits(x) : 0)).filter((r) => r[2]));
  const base = [...'aeiouAEIOUnçşΑωйи가각かﾊ\u1100\u1161\u11a8q \u0b47\u09c7\ufb01'];
  write('normalizar-mezclas', Array.from({ length: 6000 }, () => {
    const s = Array.from({ length: 1 + below(9) }, () => { const r = random(); return r < 0.3 ? pick(base) : r < 0.5 ? pick(letters) : r < 0.9 ? pick(others.concat('\u0301', '\u0308', '\u0323', '\u0307', '\u0342')) : pick(marks); }).join('');
    return [s, ...FORMS.map((f) => s.normalize(f))];
  }));
}

// ------------------------------------------------------------------ mayúsculas y minúsculas
{
  const rows = [];
  for (let c = 0; c < COUNT; c++) {
    if (isSurrogate(c)) continue;
    const s = text(c), up = s.toUpperCase(), low = s.toLowerCase();
    if (up !== s || low !== s) rows.push([s, up, low]);
  }
  write('mayusculas', rows);
  const POOL = { '': [...'aÉß Σσςﬁ.\'ŉǆǅΐ\u0301\u0345\u00adΑᾳİıiIÌ1'], tr: [...'iIıİ aJ\u0307\u0323\u0301'], az: [...'iIıİ\u0307'],
    lt: [...'iIjJįĮÌÍĨìíĩ a\u0307\u0300\u0301\u0303\u0323\u0328'], el: [...'αάὰᾶἀἄᾳᾴηήὴῆῃᾗιίϊΐῗυύϋΰῦοόωώὠῳρῥςσΣΆΉΊΪΌϑϐϕϖ ·\'a1\u0301\u0308\u0344\u0345\u0342\u0313\u0304\u0323'] };
  const mixed = [];
  for (const [language, pool] of Object.entries(POOL)) {
    for (let i = 0; i < (language === 'el' ? 3000 : 700); i++) {
      const s = Array.from({ length: 1 + below(8) }, () => pick(pool)).join('');
      mixed.push([language, s, s.toLocaleUpperCase(language || 'es'), s.toLocaleLowerCase(language || 'es')]);
    }
  }
  for (const s of ['Ο ΟΔΥΣΣΕΥΣ ΤΗΣ ΙΘΑΚΗΣ', 'άνθρωπος ή ζώο', 'Μαΐου μάιος ρωμέικα ταΰγετος', 'Ἀχιλῆος οὐλομένην ᾠδή']) mixed.push(['el', s, s.toLocaleUpperCase('el'), s.toLocaleLowerCase('el')]);
  write('mayusculas-idiomas', mixed);
}

// ------------------------------------------------------------------ orden alfabético
{
  const OPTIONS = [['es', {}], ['en', {}], ['es', { sensitivity: 'base' }], ['es', { sensitivity: 'accent' }], ['es', { sensitivity: 'case' }], ['es', { numeric: true }],
    ['es', { ignorePunctuation: true }], ['es', { caseFirst: 'upper' }]];
  const words = ['cote', 'coté', 'côte', 'côté', 'Cote', 'COTE', 'coter', 'nube', 'ñu', 'ñandú', 'nz', 'Ñu', 'oso', 'llama', 'luz', 'chico', 'curva', 'agua', 'Agua', 'ágora', 'Ángel',
    'a b', 'a-b', 'ab', 'a_b', 'a,b', 'a2', 'a10', 'a1', 'a02', '1', '2', '10', '100', '', ' ', '.', '$', '€', 'æther', 'aether', 'Straße', 'Strasse', 'strasze', 'œuvre', 'oeuvre',
    'đ', 'd', 'e', 'ø', 'o', 'p', 'z', 'ž', 'Ελλάδα', 'ελλαδα', 'ωμέγα', 'Москва', 'йод', 'иод', 'ёлка', 'елка', 'שלום', 'سلام', 'أب', 'اب', 'あい', 'アイ', 'ガ', 'か', 'カ', '漢', '字', '一', '한글', '하늘', '가',
    '①', 'ﬁn', 'fin', 'ª', 'x²', 'x2', '½', '%', '#1', '(a)', '[a]', '"a"', '¿qué?', '¡hola!', 'hola', '😀', '→', 'ı', 'i', 'İ', 'n\u0303', 'ñ', 'नमस्ते', 'ไทย'];
  const letters = [...'aabcnñoÁáàäÑNABzZ .,-_\'19é', '\u0301', '\u0303', '\u0327'];
  const rows = [];
  OPTIONS.forEach(([language, options], k) => {
    const { compare } = new Intl.Collator(language, options);
    for (const a of words) for (const b of words) if (a < b && (k < 2 || random() < 0.3)) rows.push([k, a, b, compare(a, b)]);
    for (let i = 0; i < 1500; i++) {
      const a = Array.from({ length: 1 + below(5) }, () => pick(letters)), b = [...a];
      for (let n = 1 + below(2); n; n--) b.splice(below(b.length + 1), below(2), pick(letters));
      rows.push([k, a.join(''), b.join(''), compare(a.join(''), b.join(''))]);
    }
  });
  write('orden', rows);
}
