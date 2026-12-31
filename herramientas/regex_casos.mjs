#!/usr/bin/env node
// Genera los datos de crates/regex/tests/datos/: lo que responde Node a cada patrón y texto.
//
//   node herramientas/regex_casos.mjs                      escribe patrones.json (a mano) y azar.json (30 000 al azar)
//   node herramientas/regex_casos.mjs SEMILLA N ARCHIVO    escribe solo N al azar, para una campaña: luego se prueban con
//                                                          FARO_REGEX_CASOS=ARCHIVO cargo test -p faro-regex campaña
//
// Cada fila es [patrón, marcas, error], o [patrón, marcas, texto, desde, resultado]. El resultado es null o los extremos de cada grupo, con
// -1 en los que no participan. Las mitades sueltas de una pareja no caben en JSON: van como U+F0000 más su valor.
//
// En dos cosas este V8 se equivoca y el de Chromium, más nuevo, ya no, así que ahí se pregunta a Chromium: las clases con `u` o `v` cuando no
// se distinguen las mayúsculas, y las coincidencias vacías en medio de una pareja.
import { execFileSync } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createContext, Script } from 'node:vm';

const OUT = join(dirname(fileURLToPath(import.meta.url)), '../crates/regex/tests/datos');
const HALF = /[\ud800-\udbff](?![\udc00-\udfff])|(?<![\ud800-\udbff])[\udc00-\udfff]/g;
const PAIR = /[\ud800-\udbff][\udc00-\udfff]/g;
const encode = (text) => text.replace(HALF, (half) => String.fromCodePoint(0xf0000 + half.charCodeAt(0)));

function run(pattern, flags, text, from) {
  let regex;
  try { regex = new RegExp(pattern, flags + 'dg'); } catch (error) {
    // Las marcas añadidas salen en el mensaje.
    const canonical = [...flags].sort().join('');
    const added = [...flags + 'dg'].sort().join('');
    return [encode(pattern), flags, encode(error.message.replace(`/${added}: `, `/${canonical}: `))];
  }
  regex.lastIndex = from;
  const found = regex.exec(text);
  return [encode(pattern), flags, encode(text), from, found && [...found.indices].flatMap((pair) => pair ?? [-1, -1])];
}

/** Si la respuesta de Node no es de fiar. */
function isDoubtful(pattern, flags, text, from, result) {
  if (!/[uv]/.test(flags)) return false;
  if (flags.includes('i') || /\(\?[ims]*-?[ims]*:/.test(pattern)) return true;
  if (!result) return false;
  const inside = new Set([...text.matchAll(PAIR)].map((pair) => pair.index + 1));
  return result.some((at) => inside.has(at));
}

/** Las respuestas de Node, corregidas con las de Chromium. Los patrones que tardan una eternidad se descartan. */
function answers(all) {
  const context = createContext({ run, row: null });
  const script = new Script('run(...row)');
  const cases = [], rows = [];
  for (const row of all) {
    context.row = row;
    try { rows.push(script.runInContext(context, { timeout: 100 })); } catch (error) {
      if (error.code !== 'ERR_SCRIPT_EXECUTION_TIMEOUT') throw error;
      continue;
    }
    cases.push(row);
  }
  if (cases.length < all.length) console.log(`${all.length - cases.length} casos descartados por lentos`);
  const doubtful = rows.flatMap((row, i) => (row.length > 3 && isDoubtful(cases[i][0], cases[i][1], cases[i][2], cases[i][3], row[4]) ? [i] : []));
  const oracle = join(dirname(fileURLToPath(import.meta.url)), 'oraculo.mjs');
  // Más de unos pocos miles no caben en una página.
  for (let start = 0; start < doubtful.length; start += 4000) {
    const part = doubtful.slice(start, start + 4000);
    const script = `const HALF = ${HALF}; const encode = ${encode}; const run = ${run}; const cases = ${JSON.stringify(part.map((i) => cases[i]))}`;
    const page = `<!DOCTYPE html><meta charset="utf-8"><script>${script.replaceAll('</s', '<\\/s')}</script>`;
    const answer = execFileSync('node', [oracle, 'evaluar', '-', 'JSON.stringify(cases.map((row) => run(...row)))'], { input: page, maxBuffer: 1 << 28 });
    JSON.parse(JSON.parse(answer)).forEach((row, i) => { rows[part[i]] = row; });
  }
  console.log(`${doubtful.length} casos respondidos por Chromium`);
  return rows;
}

const write = (file, rows) => writeFileSync(file, '[\n' + rows.map((r) => JSON.stringify(r)).join(',\n') + '\n]\n');

// ---------------------------------------------------------------------------------------------------------------- Azar

function* randomCases(seed, count) {
  const random = () => { seed = (seed + 0x6d2b79f5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 2 ** 32; };
  const below = (n) => Math.floor(random() * n);
  const pick = (list) => list[below(list.length)];
  const many = (n, make) => Array.from({ length: below(n + 1) }, make).join('');

  const LETTERS = ['a', 'a', 'a', 'b', 'b', 'c', 'A', 'B', '1', ' ', '_', '-', 'k', 'K', 's', 'ſ', 'K', 'ß', 'ẞ', 'é', 'É', 'ÿ', 'Ÿ', 'µ', 'μ', 'σ', 'ς', 'Σ', 'İ', 'ı', 'i', 'I', 'ǆ', 'ǅ', '\n', '\u2028', '😀', '😁', '𐐀', '𐐨', '\ud83d', '\ude00', '👍🏽', '🇪🇸'];
  const SIMPLE = LETTERS.slice(0, 7);
  let letters, flags, names, depth;
  const letter = () => pick(letters);
  const escaped = () => letter().replace(/[-\n]/g, (c) => (c === '\n' ? '\\n' : '\\x2d'));
  const isUnicode = () => /[uv]/.test(flags);
  const PROPERTIES = ['L', 'Lu', 'Ll', 'Nd', 'ASCII', 'Any', 'Script=Greek', 'scx=Grek', 'Emoji', 'Alphabetic', 'gc=P', 'White_Space', 'Lowercase', 'Uppercase'];
  const STRINGS = ['RGI_Emoji', 'Emoji_Keycap_Sequence', 'RGI_Emoji_Flag_Sequence', 'Basic_Emoji'];

  function classEscape() {
    if (isUnicode() && random() < 0.4) {
      if (flags.includes('v') && random() < 0.3) return `\\p{${pick(STRINGS)}}`;
      return `\\${pick('pP')}{${pick(PROPERTIES)}}`;
    }
    return '\\' + pick('dDwWsS');
  }
  function range() {
    const [a, b] = [escaped(), escaped()];
    return random() < 0.9 && a > b ? `${b}-${a}` : `${a}-${b}`;
  }
  function setOperand() {
    const r = random();
    if (r < 0.2) return `\\q{${Array.from({ length: 1 + below(3) }, () => many(3, escaped)).join('|')}}`;
    if (r < 0.45 && depth < 4) { depth++; const inner = setClass(); depth--; return inner; }
    if (r < 0.6) return classEscape();
    return escaped();
  }
  function setClass() {
    const open = random() < 0.2 ? '[^' : '[';
    const r = random();
    if (r < 0.2) return open + setOperand() + '&&' + setOperand() + (random() < 0.3 ? '&&' + setOperand() : '') + ']';
    if (r < 0.4) return open + setOperand() + '--' + setOperand() + (random() < 0.3 ? '--' + setOperand() : '') + ']';
    return open + many(4, () => (random() < 0.4 ? range() : setOperand())) + ']';
  }
  function charClass() {
    if (flags.includes('v')) return setClass();
    return (random() < 0.3 ? '[^' : '[') + many(4, () => { const r = random(); return r < 0.4 ? range() : r < 0.6 ? classEscape() : r < 0.65 ? '-' : r < 0.67 ? '\\b' : escaped(); }) + ']';
  }
  function atom() {
    const r = random();
    if (depth > 4 || r < 0.42) return letter();
    if (r < 0.5) return charClass();
    if (r < 0.55) return classEscape();
    if (r < 0.6) return '.';
    if (r < 0.67) return pick(['^', '$', '\\b', '\\B']);
    if (r < 0.72) return names && random() < 0.4 ? `\\k<${pick('xyz')}>` : '\\' + (1 + below(4));
    depth++;
    const inside = disjunction();
    depth--;
    if (r < 0.82) return `(${inside})`;
    if (r < 0.88) return `(?:${inside})`;
    if (r < 0.94) return `(?${pick(['=', '!', '<=', '<!', '<=', '<!'])}${inside})`;
    if (r < 0.96) return `(?${pick(['i', '-i', 's', 'm', '-s', 'i-m', '-im', 'ims'])}:${inside})`;
    return names ? `(?<${pick('xyz')}>${inside})` : `(${inside})`;
  }
  function quantifier() {
    if (random() < 0.65) return '';
    return pick(['*', '+', '?', '{2}', '{1,}', '{0,2}', '{1,3}', '{0}', '{2,}']) + (random() < 0.35 ? '?' : '');
  }
  const term = () => {
    const what = atom();
    // Casi ninguna de estas se puede repetir, y un error de sintaxis no prueba nada más.
    const isAssertion = /^(?:[$^]$|\\b$|\\B$|\(\?<?[=!])/.test(what);
    return isAssertion && random() < 0.95 ? what : what + quantifier();
  };
  const disjunction = () => Array.from({ length: random() < 0.7 ? 1 : 2 + below(2) }, () => many(4, term)).join('|');

  // Trozos sueltos, para los errores de sintaxis: casi nada de esto encaja.
  const SOUP = ['(', ')', '[', ']', '{', '}', '*', '+', '?', '|', '^', '$', '.', '\\', '/', '-', '--', '&&', '&', ',', '<', '>', '=', '!', ':', 'a', 'b', 'k', 'u', 'x', 'c', 'q', 'p', '0', '1', '2', '7', '8', '(?', '(?:', '(?=', '(?!', '(?<=', '(?<!', '(?<x>', '(?<y>', '(?<', '(?i:', '(?-i:', '(?i-', '\\1', '\\2', '\\k<x>', '\\k<', '\\k', '\\u', '\\u{', '\\u0061', '\\u{61}', '\\ud83d', '\\ude00', '\\x', '\\x61', '\\c', '\\cA', '\\c1', '\\0', '\\00', '\\08', '\\8', '\\377', '\\400', '\\p', '\\p{', '\\p{L}', '\\p{Lx}', '\\P{RGI_Emoji}', '\\p{RGI_Emoji}', '\\q{', '\\q{ab|c}', '\\d', '\\w', '\\W', '\\b', '\\B', '\\-', '\\_', '\\/', '{1}', '{1,', '{2,1}', '{,1}', '[a-', '[^', '[b-a]', '[\\d-a]', '[a-\\d]', '😀', '\ud83d', 'é'];

  for (let i = 0; i < count; i++) {
    flags = pick(['', '', 'u', 'v', 'v']) + (random() < 0.4 ? 'i' : '') + (random() < 0.15 ? 'm' : '') + (random() < 0.15 ? 's' : '') + (random() < 0.1 ? 'y' : '');
    // Con dos letras casi todo coincide, y es donde se ve en qué orden se prueban los caminos.
    letters = pick([['a', 'b'], ['a', 'b'], SIMPLE, LETTERS]);
    names = random() < 0.3;
    depth = 0;
    const pattern = random() < 0.3 ? many(7, () => pick(SOUP)) : disjunction();
    const text = Array.from({ length: below(16) }, () => (letters.length === 2 || random() < 0.7 ? letter() : pick(LETTERS))).join('');
    yield [pattern, flags, text, random() < 0.8 ? 0 : below(text.length + 2)];
  }
}

// -------------------------------------------------------------------------------------------------------------- A mano

/** Lo que usan las páginas de verdad, y los rincones de la norma. Cada patrón se prueba con todos los textos de su grupo. */
const GROUPS = [
  [['', 'i'], ['hola mundo', '  Hola  Mundo ', '', 'x', 'HOLA', 'foo-bar_baz', '\t\n a', 'á é'], [
    'hola', '^\\s+|\\s+$', '\\s+', '^$', '\\bmundo\\b', '\\w+', '\\W+', '(\\w+)\\s(\\w+)', '-(.)', '[aeiou]', '[^aeiou]+', '(?:^|\\s)hola(?:\\s|$)', 'mundo$', '^hola', 'h|m', '[A-Z]', '([A-Z])', '[^\\x00-\\x7f]', '.', '.*', '.+?', '.{3}', '\\S+$', 'o(?= )', 'o(?! )', '(?<=l)a', '(?<!l)[ao]', '(o)(?=\\b)', '\\b', '\\B', '$', '(?:)']],
  [['', 'u', 'v'], ['2024-02-29', '2024-02-29T12:34:56.789Z', '12/25/1999', '1.5e10', '-0.25', '#ff00aa', '#abc', 'rgb(1, 2,3)', '10px', '1e', '0x1F', '', '127.0.0.1'], [
    '^(\\d{4})-(\\d{2})-(\\d{2})$', '(\\d+)-(\\d+)', '^(\\d{4})-(\\d\\d)-(\\d\\d)(?:T(\\d\\d):(\\d\\d)(?::(\\d\\d)(?:\\.(\\d+))?)?)?(Z|[+\\x2d]\\d\\d:?\\d\\d)?$', '(?<m>\\d+)\\/(?<d>\\d+)\\/(?<y>\\d+)', '^[+\\x2d]?(?:\\d+\\.?\\d*|\\.\\d+)(?:[eE][+\\x2d]?\\d+)?$', '^#([\\da-f]{3}){1,2}$', '^#?([a-f\\d]{2})([a-f\\d]{2})([a-f\\d]{2})$', 'rgb\\(\\s*(\\d+)\\s*,\\s*(\\d+)\\s*,\\s*(\\d+)\\s*\\)', '^(-?\\d+(?:\\.\\d+)?)(px|em|%)?$', '\\B(?=(\\d{3})+(?!\\d))', '^(?:(?:25[0-5]|2[0-4]\\d|1?\\d?\\d)(?:\\.(?!$)|$)){4}$', '^0x[\\dA-F]+$', '\\d(?=(?:\\d{2})+$)']],
  [['', 'u', 'i'], ['https://usuario:clave@ejemplo.com:8080/a/b.html?x=1&y=2#z', '//cdn.es/x.js', 'mailto:a@b.co', '/ruta/relativa', 'a.b@c-d.org', 'archivo.tar.gz', '?a=b&a=c', 'juan@', ''], [
    '^(?:([a-z][a-z\\d+.\\x2d]*):)?(?:\\/\\/(?:([^:@/]*)(?::([^:@/]*))?@)?([^:/?#]*)(?::(\\d+))?)?([^?#]*)(?:\\?([^#]*))?(?:#(.*))?$', '^https?:\\/\\/', '^([a-z][a-z\\d.+\\x2d]*:)?\\/\\/', '^[^\\s@]+@[^\\s@]+\\.[^\\s@]+$', '\\.([^.]+)$', '\\.(?:js|css|html?)(?:$|\\?)', '([^&=?]+)=([^&]*)', '[?&]a=([^&#]*)', '^.*\\/|\\.[^.]*$', '\\/+$', '^\\/|\\/$', '(\\w+)\\.(\\w+)\\.(\\w+)']],
  [['', 's', 'i'], ['<div class="a b">x</div>', '<br/>', '<p>uno</p><p>dos</p>', "<a href='x' disabled>", '<!-- c --><b>', '&amp;&#39;&lt;', '<script>\nvar a;\n</script>', 'sin etiquetas', '<<a>>'], [
    '<([a-z]+)[^>]*>(.*?)<\\/\\1>', '<[^>]+>', '<(\\w+)\\s*\\/?>(?:<\\/\\1>|)', '^<([a-z][^\\/\\0>:\\x20\\t\\r\\n\\f]*)[\\x20\\t\\r\\n\\f]*\\/?>(?:<\\/\\1>|)$', '([\\w-]+)(?:\\s*=\\s*(?:"([^"]*)"|\'([^\']*)\'|(\\S+)))?', '&(?:amp|lt|#(\\d+));', '<!--[\\s\\S]*?-->', '<!--(?!>)[\\S\\s]*?-->', '<script\\b[^>]*>([\\s\\S]*?)<\\/script>', '^\\s*<(!|\\w)', '["\']', '>\\s*<']],
  [['', 'm', 'ms', 'mu'], ['uno\ndos\r\ntres', '\n', 'a\u2028b\u2029c', '', '\r\r', 'línea sola', '\n\n\nfin\n'], [
    '^', '$', '^.*$', '^\\w+$', '\\n', '^$', '.+', '[^]+', '[]', '[^\\n]+$', '\\r\\n?|\\n', '^dos', 'dos$', '(?<=^)t', '^\\s*$', '\\s$']],
  [['', 'i', 'u'], ['aaab', 'aaaa', 'abcabc', 'abab', 'ababab', 'aabbcc', 'ABab', 'b', '', 'zaacbbbcac', 'abcdefedcba', 'aaaaaaaaaaaaab'], [
    '(a*)*', '(a*)+', '(?:a*)*b', '(a|ab)(c|bcd)(d*)', '(z)((a+)?(b+)?(c))*', '(?=(a+))a*b\\1', '(?=(a+))', '(.*?)a(?!(a+)b\\2c)\\2(.*)', '(a+)\\1', '(ab)*\\1', '(?:(a)|b)*', '(?:(a)|(b)|(c))*', '(a?)*?b', '(a??)*', '(a*?)*?$', '((a)|b)+?$', '(?:a{2})+', 'a{2,3}', 'a{2,3}?', 'a{0}b', '(a){0}b\\1', '(?:a|b){2,}?c?', '(\\2a)(\\1)', '(a\\1)', '\\1(a)', '(?<=(a))b\\1', '(?<=\\1(a))b', '(?<=(\\w)(\\w+))c', '(?<=(\\w+)(\\w))c', '(?<=a{2})b', '(?<=^a*)b', '(?<=(a|b)+)c', '(?<!(a))b', '(?<=\\b\\w)b', '(?=(?=(a)))\\1', '(?!(?!(a)))\\1', '(?:)*?a', '(?:){3}a', '(){2,}a', '(?=a){2}', '(?=a)*', '(?=(a))?', '(?:(?=(a)))?b', '(?:(?=(a))a)+b', '([abc])*?c\\1', '(a(b(c)?)?)?', '^(?:a?)?$', '(?:a+)+$', '(a|aa)+$', '(?:a|aa)+?$', '^(a+)\\1*,?\\1+$', '(?<x>a)|(?<x>b)', '(?:(?<x>a)|(?<x>b))\\k<x>', '(?:(?:(?<x>a)|(?<x>b)|c)\\k<x>){2}', '(?<x>a)(?<y>b)?\\k<y>\\k<x>', '\\k<x>(?<x>a)']],
  [['i', 'iu', 'iv', ''], ['Straße STRASSE ẞ', 'ſſ', 'K k K', 'ΣΑΣ σας ς', 'İıIi', 'ÅÅå', 'ǅǄǆ', 'ŸÿY', 'µμΜ', 'éÉ', '𐐀𐐨', 'ΐΐ', 'ﬅﬆ', 'θϴϑ', 'Ωωw', 'ꭰᎠ', 'ᏸᏰ', 'ᲀвВ', 'Ꞔꞔ'], [
    'ß', 'ẞ', 's+', 'ſ', 'k+', '\u212a', 'σ+', 'ς', '[ς]', '[σ-τ]+', 'i+', 'ı', 'İ', '\u00e5+', 'ǆ+', 'ǅ', 'ÿ+', 'y', 'µ+', 'μ+', '[^k]+', '[^ſ]+', '\\w+', '\\W+', '[\\w]+', '[^\\W]+', '[^\\w]+', '\\b', '\\B', 'é{2}', '𐐀+', '[𐐀]+', '(.)\\1', 'ΐ', '\u0390+', 'ﬅ+', 'θ+', 'ω+', '[ꭰ]+', 'Ꮠ+', 'в+', 'ꞔ+', '[a-z]+', '[A-Z]+', '[^a-z]+', '[à-þ]+', '[\\x00-\\x7f]+']],
  [['u', '', 'v', 'ui', 'su'], ['😀', 'a😀b', '\ud83d', '\ude00', '\ud83d\ud83d\ude00', '\ude00\ud83d', '😀😁', 'ab', '', '👨‍👩‍👧', '🇪🇸🇫🇷', '𝒳'], [
    '.', '^.$', '..', '^..$', '[😀]', '[^😀]', '[😀-😂]', '\\ud83d', '\\ude00', '\\ud83d\\ude00', '\ud83d', '\ude00', '[\ud83d]', '[^\ud83d]', '[\\ud83d\\ude00]', '\\ud83d+', '😀{2}', '(?<=\ud83d)\ude00', '(?<=\\ud83d)', '(?<=.)b', '(?<=^.)b', '(?<!\ud83d)\ude00', '(.)\\1', '(\ud83d)\\1', '(?=.b).', '\\S', '\\W', '\\B', '.*?b', '[^a]*b', '[^]', '(?<=(.))$', '.{1,2}$', '\\u{1f600}', '\\u{1F468}', '\u{1f1ea}.']],
  [['u', 'v', 'iu', 'iv'], ['Hola, ¿qué tal? 123', 'Привет мир', 'αβγ ΑΒΓ', '漢字かな', '٣٤٥', '😀👍🏽', 'a_b', 'Ⅷ ª', '\u0301e\u0301', ''], [
    '\\p{L}+', '\\P{L}+', '\\p{Lu}', '\\p{Uppercase_Letter}', '\\p{Ll}+', '\\P{Ll}+', '\\p{Script=Cyrillic}+', '\\p{sc=Grek}+', '\\p{scx=Hira}+', '\\p{Script_Extensions=Han}+', '\\p{Nd}+', '\\p{N}+', '\\p{Emoji}+', '\\p{Emoji_Presentation}', '\\p{Extended_Pictographic}', '\\p{P}+', '\\p{gc=Po}', '\\p{General_Category=Decimal_Number}', '\\p{Any}+', '\\p{ASCII}+', '\\p{Assigned}+', '\\P{Any}', '[\\p{L}\\p{N}]+', '[^\\p{L}]+', '[\\P{L}]+', '\\p{M}', '\\p{White_Space}', '\\p{ID_Start}\\p{ID_Continue}*', '\\p{Alphabetic}+', '[^\\P{Lu}]+', '\\P{Lowercase}+', '[^\\P{Lowercase}]+']],
  [['v', 'iv'], ['abc', 'ABC', '😀', '👍🏽👍', '🇪🇸', '1️⃣1', 'ch c h', 'llama', 'é', '-&!', '', '👨‍👩‍👧x', 'ßSſ'], [
    '[a-c&&b-d]', '[[a-c]&&[b-d]]+', '[[a-z]--b]+', '[\\w--[aeiou]]+', '[\\w--\\d]+', '[^[a-b]]', '[^\\q{a|b}]', '[\\q{ch|ll}]', '[\\q{ch|ll|c}\\p{L}]', '[\\q{abc|ab|a|}]c?', '[\\q{}]', '[\\q{}a]b', '\\p{RGI_Emoji}', '^\\p{RGI_Emoji}$', '^[\\p{RGI_Emoji}--\\q{😀}]', '[\\p{RGI_Emoji}&&\\p{Emoji}]', '\\p{Emoji_Keycap_Sequence}', '\\p{RGI_Emoji_Flag_Sequence}', '\\p{RGI_Modifier_Sequence}', '\\p{RGI_Emoji_ZWJ_Sequence}', '\\p{Basic_Emoji}', '\\p{RGI_Emoji_Tag_Sequence}', '(?<=\\p{RGI_Emoji})x', '(?<=[\\q{abc|bc}])$', '(?<=([\\q{ab|b}]))c', '[\\-\\&\\!]+', '[\\p{Lu}--[A-B]]', '[^\\p{Lu}]', '[\\P{Lu}&&\\p{L}]', '[\\p{L}--\\p{Lu}]+', '[s--S]', '[\\q{CH|LL}]', '[\\w&&[^a]]+', '[^\\W]+', '[[\\q{a|b}ab]--\\q{a}]', '[]', '[^]', '[\\q{a|b}&&\\q{b|cc}]', '[\\q{abc}--\\q{ABC}]', '[\\S--\\w]', '[_^]', '[a^b]', '[\\b]', '[a\\-z]']],
  [['', 'i', 'u', 'm', 's'], ['Ab\naB', 'ab', 'AB', 'a\nb', 'aſK', ''], [
    '(?i:a)b', '(?i:A)B', 'a(?i:B)', '(?-i:a)b', '(?i:a(?-i:b))', '(?m:^)a', '(?-m:$)', '(?m:b$)', 'a(?s:.)b', 'a(?-s:.)b', '(?s-i:a.b)', '(?i:(a))\\1', '(a)(?i:\\1)', '(?i:[a-b]+)', '(?i:\\w+)', '(?i:\\b)', '(?i:s)', '(?i-ms:A.B)', '(?ims:^a.b$)', '(?i:a|(?-i:B))+']],
  [['', 'i'], ['a-b', ']', '{', '}', 'a{1', 'a{,2}', '\\c', '\\', '\x01', 'c', '\x00', '8', '\x01a', 'S', '-', 'a]', 'k', 'k<x>', 'u', 'x1', 'u{61}', 'uuu', 'p{L}', '\x11', '\x1f', '_', '\u0008', '\u000b', '/', 'aaa'], [
    ']', '{', '}', 'a{1', 'a{,2}', 'a{', '{}', '\\c', '\\c1', '\\ca', '[\\c]', '[\\c1]', '[\\c_]', '[\\ca]', '[\\c*]', '\\1', '\\8', '\\9', '\\10', '\\01', '\\018', '\\377', '\\400', '[\\1]', '[\\8]', '[\\18]', '\\0', '[\\0]', '\\k', '\\k<x>', '\\k<x', '\\u', '\\x', '\\x1', '\\u12', '\\u{61}', '\\u{3}', '\\p{L}', '\\P', '\\a', '\\-', '[\\-]', '[\\w-a]', '[a-\\w]', '[\\d-\\w]', '[--\\d]', '[\\s-\\x20]', '[a-]', '[-a]', '[]a]', '[^]a]', '[[]', '[[a]]', '(?=a)*', '(?=a)+a', '(?!a){2}', '(?=(a))*a\\1', '\\_', '\\/', '[/]', '/', '[\\b]', '\\v', '\\f', '\\t', '()\\1', '(?:\\1)(a)', '\\2(a)', '(a)\\2', '(a)\\11', 'a{01}', 'a{2}{', '\\c\\1']],
];

/** Patrones mal escritos, con todas las marcas. */
const WRONG = [
  '(', ')', '(a', 'a)', '((a)', '[', '[a', '[a-', '[\\', '\\', 'a\\', '*', '+', '?', '{1}', 'a**', 'a+*', 'a???', 'a{1}{2}', 'a{2,1}', 'a{99999999999,99999999998}', '^*', '$+', '\\b?', '\\B*', '|*', '(*)', '(?', '(?)', '(?a)', '(?<', '(?<a', '(?<>a)', '(?<1>a)', '(?<a-b>c)', '(?<a>b)(?<a>c)', '(?<a>b)|(?<a>c)', '(?:(?<a>b)|c)(?<a>d)', '(?:(?<a>b)|(?<a>c))(?<a>d)', '(?<a>(?<a>b))', '(?<a>(?<a>b)|c)', '((?<a>b)|x)|(?<a>c)', '\\k<a>', '\\k<a>(?<a>b)', '\\k<b>(?<a>b)', '\\k(?<a>b)', '\\k<(?<a>b)', '\\k<a(?<a>b)', '[\\k](?<a>b)', '[\\k<a>](?<a>b)', '(?<ñ>a)', '(?<𝒳>a)', '(?<\\u{1d4b3}>a)', '(?<\\ud835\\udcb3>a)', '(?<\\u0061>a)', '(?<\\u0031>a)', '(?<\\x61>a)', '(?<a\\u>a)', '(?<$>a)', '(?<_\u200d>a)', '(?<\u200d>a)', '(?<\ud835>a)', '(?<😀>a)', '(?i)', '(?i', '(?i:', '(?ii:a)', '(?i-i:a)', '(?-:a)', '(?-', '(?--i:a)', '(?i--m:a)', '(?i-:a)', '(?g:a)', '(?u:a)', '(?iu:a)', '(?ims-:a)', '(?i-m-s:a)', '(?=a', '(?<=a', '(?<=a)*', '(?<!a)+', '(?<=a){2}', '(?=a)*', '(?!a)?', '(?=a){', '[b-a]', '[\\d-a]', '[a-\\d]', '[\\w-\\d]', '[a-b-c]', '[z-a-b]', '[😁-😀]', '[😀-😁]', ']', '{', '}', 'a{', 'a{1', 'a{1,', 'a{1,2', 'a{a}', '{a}', '{}', '\\u', '\\u1', '\\u{', '\\u{}', '\\u{110000}', '\\u{10ffff}', '\\u{61', '\\u{g}', '\\x', '\\x1', '\\xg1', '\\c', '\\c1', '\\cA', '\\0', '\\00', '\\01', '\\08', '\\1', '\\2(a)', '\\8', '\\9', '\\10', '[\\1]', '[\\0]', '[\\00]', '[\\8]', '[\\c]', '[\\c1]', '[\\u]', '[\\x]', '[\\B]', '[\\b]', '[\\-]', '\\-', '\\a', '\\e', '\\_', '\\ ', '\\/', '\\é', '[\\a]', '\\p', '\\p{', '\\p{}', '\\pL', '\\p{L', '\\p{l}', '\\p{Lx}', '\\p{L}', '\\P{L}', '\\p{Greek}', '\\p{Script}', '\\p{Script=}', '\\p{Script=greek}', '\\p{Script=Grek}', '\\p{sc=L}', '\\p{gc=L}', '\\p{gc=Greek}', '\\p{=L}', '\\p{L=}', '\\p{ L}', '\\p{InBasicLatin}', '\\p{IsGreek}', '\\p{ASCII=Yes}', '\\p{RGI_Emoji}', '\\P{RGI_Emoji}', '[^\\p{RGI_Emoji}]', '[\\p{RGI_Emoji}]', '[\\p{X}]', '[\\p]', '\\p{Other_Alphabetic}', '\\p{Block=Basic_Latin}', '\\p{Line_Break=AL}', '\\p{Cn}', '\\p{Unknown}', '\\p{sc=Unknown}', '\\p{sc=Zzzz}', '[a--b]', '[a---b]', '[a&&b]', '[a&&&b]', '[a&&&&b]', '[&&a]', '[a&&]', '[a--]', '[--a]', '[a&&b--c]', '[ab&&c]', '[a&&bc]', '[a-z&&b]', '[a&&a-z]', '[a-z--b]', '[(]', '[)]', '[[]', '[]]', '[{]', '[}]', '[/]', '[|]', '[-]', '[-a]', '[a-]', '[!!]', '[##]', '[$$]', '[%%]', '[**]', '[++]', '[,,]', '[..]', '[::]', '[;;]', '[<<]', '[==]', '[>>]', '[??]', '[@@]', '[^^]', '[a^^]', '[^^^]', '[``]', '[~~]', '[!]', '[&]', '[a&b]', '[\\&&]', '[\\q]', '[\\q{]', '[\\q{a]', '[\\q{a|b}]', '[\\q{|}]', '[^\\q{ab}]', '[^\\q{a}]', '[^\\q{}]', '[^[\\q{ab}]]', '[^\\q{ab}&&a]', '[^\\q{ab}--\\q{ab}]', '[\\q{a}-b]', '[a-\\q{b}]', '[[a]-b]', '[a-[b]]', '[[a]', '[a[b]', '[[a]]]', '\\q{a}', '[\\q{(}]', '[\\q{\\(}]', '[\\q{--}]', '[\\q{a--}]', '[[a-z]&&[aeiou]]', '[[a-z]--[aeiou]--x]', '[[a-z]&&[aeiou]--x]', '[\\!\\#\\%\\,\\:\\;\\<\\=\\>\\@\\`\\~]', '[\\"]', "[\\']",
];

/** Textos largos, donde se notan los atajos: el resultado tiene que ser el mismo que sin ellos. */
function* longCases() {
  const words = 'el veloz murciélago hindú comía feliz cardillo y kiwi mientras la cigüeña tocaba el saxofón '.repeat(12);
  const spaced = 'a'.repeat(50) + ' '.repeat(80) + 'b' + '\n'.repeat(20) + 'ab'.repeat(60) + 'c';
  for (const pattern of ['saxofón el', 'kiwi (\\w+) la', '.*kiwi', '.*?kiwi', '(?:\\w+ )+kiwi', '\\s+$', '\\s{3,}b', 'a+b', '[^b]*b', '(ab)+c', '(?:ab)+?c', '(a|b)*c', 'a.*b.*c', '(?<=kiwi) (\\S+)', '\\bcig\\S+', '(\\S+) \\1', '(\\S+ ).*\\1', '.{40,60}x', 'zzz', '[xyz]', '(?:feliz|kiwi) ', 'é|ü', '\\n+', '[\\s\\S]*c', 'c$', 'b{2}', '(?:a|b){5,100}c', '\\w{20}']) {
    for (const text of [words, spaced]) for (const flags of ['', 'i', 'u', 's']) for (const from of [0, 60]) yield [pattern, flags, text, from];
  }
}

function* handmade() {
  for (const [flagSets, texts, patterns] of GROUPS) {
    for (const pattern of patterns) for (const flags of flagSets) for (const text of texts) {
      yield [pattern, flags, text, 0];
      if (text.length > 2) yield [pattern, flags, text, 2];
      if (texts.length < 10) yield [pattern, flags + 'y', text, 0];
    }
  }
  for (const pattern of WRONG) for (const flags of ['', 'u', 'v', 'iv']) yield [pattern, flags, 'ab', 0];
  yield* longCases();
}

const [seed, count, file] = process.argv.slice(2);
if (seed) {
  write(file, answers([...randomCases(+seed, +count)]));
} else {
  mkdirSync(OUT, { recursive: true });
  const unique = new Map([...handmade()].map((row) => [JSON.stringify(row), row]));
  write(join(OUT, 'patrones.json'), answers([...unique.values()]));
  write(join(OUT, 'azar.json'), answers([...randomCases(20261229, 30000)]));
}
