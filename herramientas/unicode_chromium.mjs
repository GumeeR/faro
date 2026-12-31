#!/usr/bin/env node
// Genera los datos de crates/unicode/tests/datos/ que salen de Chromium: cortes de línea y texto bidireccional.
//
//   node herramientas/unicode_chromium.mjs
//
// Los cortes de línea se leen de la maquetación: en una caja de ancho cero, cada corte posible es una línea nueva. Los de cada carácter
// suelto, que son cientos de miles, se le piden a `Intl.v8BreakIterator`, que usa las mismas reglas sin maquetar.
import { execFileSync } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));
const OUT = join(HERE, '../crates/unicode/tests/datos');
const write = (name, rows) => writeFileSync(join(OUT, name + '.json'), '[\n' + rows.map((r) => JSON.stringify(r)).join(',\n') + '\n]\n');

/** Lo que devuelve `body`, el cuerpo de una función, ejecutado en una página en blanco. */
function inPage(body) {
  const page = `<!DOCTYPE html><meta charset="utf-8"><body><script>window.resultado = (() => { ${body} })()</script>`;
  const out = execFileSync('node', [join(HERE, 'oraculo.mjs'), 'evaluar', '-', 'JSON.stringify(resultado)'], { input: page, maxBuffer: 1 << 28 });
  return JSON.parse(JSON.parse(out));
}

let seed = 20261230;
const random = () => { seed = (seed + 0x6d2b79f5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 2 ** 32; };
const below = (n) => Math.floor(random() * n);
const pick = (list) => list[below(list.length)];
const some = (list, n) => Array.from({ length: n }, () => pick(list)).join('');

// ------------------------------------------------------------------ cortes de línea
const CONFIGURATIONS = [
  ['', ''], ['line-break:strict', ''], ['line-break:loose', ''], ['line-break:anywhere', ''], ['word-break:break-all', ''],
  ['word-break:keep-all', ''], ['word-break:break-all;line-break:strict', ''], ['line-break:normal', 'ja'], ['line-break:loose', 'ja'],
  ['line-break:strict', 'ja'], ['word-break:keep-all;line-break:loose', ''],
];
{
  const ASCII = [...'aZb19 .,:;?!-/()[]{}<>"\'%$#@&*+=_|~^`\\'];
  const LATIN = [...'éñÜß»«¿¡§¶°´¢£¥±×÷·€…—–‐“”‘’„‹›\u00a0\u202f'];
  const ASIAN = [...'漢字かなカナぁッーゝ々〻、。，．「」（）・：；！？〜゠％℃￥…‥‼⁇가각각\u3000ｱｶﾞ･'];
  const OTHER = ['א', 'ב', 'ا', 'ب', '٣', '٪', '\u200b', '\u2060', '\u200d', '\u0301', '\u0308', '🇪', '🇸', '👍', '🏽', '😀', '\ufffc', 'α', 'Ж', '५', 'क',
    '\u2003', '©', '№', '\u2028', '\n', '\t', '\u25cc'];
  const real = ['El señor O’Brien pagó 3.141,59 € (IVA incl.) el 29/12/2026 a las 10:30.', '«¿Qué?», dijo. “Nada…” —contestó— y/o se fue.',
    'https://ejemplo.es/ruta/a_b?c=d&e=%20f#g', 'user@example.com', 'ABCD-1234 -5 3-4 $-5 (-1)', 'état-major, porte-monnaie, aujourd’hui', '日本語の文章です。「はい」と、言った！ＡＢＣ　１２３％',
    'これはテストです。長音ーと小さいっ。', '中文，標點符號：「測試」（括號）。', '안녕하세요, 세계! 한국어 문장입니다.', 'שלום עולם, 123.', 'مرحبا بالعالم، ١٢٣٫٤',
    '10 000 $ 20% 5°C 1/2 3×4 a=b', 'C++ C# .NET a.b.c 1.2.3', '(a)(b) [c]d {e}f', '👨‍👩‍👧 👍🏽 🇪🇸🇫🇷 1️⃣', '…y así… «sí» "no"'];
  const pools = [ASCII, [...ASCII, ...LATIN], [...ASCII, ...LATIN, ...ASIAN], [...LATIN, ...ASIAN, ...OTHER], [...ASCII, ...OTHER]];
  const cases = [];
  for (let k = 0; k < CONFIGURATIONS.length; k++) {
    for (const text of real) cases.push([text, k]);
    for (let i = 0; i < (k ? 1500 : 6000); i++) {
      // Lo que no ocupa sitio cabe en una caja de ancho cero, y ahí no se ve el corte.
      const text = some(pools[i % pools.length], 2 + below(12)).replace(/([\s\u200b\ufffc\u2060])[\u0301\u0308\u200d\u2060\u200b]+/g, '$1').replace(/\u2028\u3000|^[\u0301\u0308]+|🏽(?=🏽)/gu, '');
      // Con `break-all`, Blink deja de cortar detrás de una letra con dos marcas o a la vez con una marca y en un cambio de sentido.
      if (k === 4 || k === 6) if (/[\u0301\u0308]([\u0301\u0308]|.*[א-٩])|[א-٩].*[\u0301\u0308]/u.test(text)) continue;
      // Con `keep-all` no ve las marcas que hay entre dos caracteres ASCII.
      if ((k === 5 || k === 10) && /[\u0301\u0308][!-~]/.test(text)) continue;
      if (text) cases.push([text, k]);
    }
  }
  const breaks = inPage(`
    const CONFIGURATIONS = ${JSON.stringify(CONFIGURATIONS)}, cases = ${JSON.stringify(cases)};
    const style = document.createElement('style');
    style.textContent = 'div { white-space: pre-wrap; width: 0; font: 16px Arial }';
    document.head.append(style);
    const out = [];
    for (let start = 0; start < cases.length; start += 1000) {
      const box = document.createElement('section'), part = cases.slice(start, start + 1000);
      const divs = part.map(([text, k]) => {
        const div = document.createElement('div');
        [div.style.cssText, div.lang] = CONFIGURATIONS[k];
        div.textContent = text;
        box.append(div);
        return div;
      });
      document.body.append(box);
      divs.forEach((div, k) => {
        const range = document.createRange(), found = [];
        let previous = null, at = 0;
        for (const c of part[k][0]) {
          range.setStart(div.firstChild, at);
          range.setEnd(div.firstChild, at + c.length);
          const top = range.getClientRects()[0]?.top ?? previous;
          if (previous !== null && top > previous + 4) found.push(at);
          previous = top;
          at += c.length;
        }
        out.push(found);
      });
      box.remove();
    }
    return out;`);
  write('lineas', cases.map(([text, k], i) => [text, k, breaks[i]]));
}
{
  const TEMPLATES = [['é', 'é'], ['漢', '漢'], ['٣', '٣'], ['\u202f', 'é'], ['»', '«'], ['、', '、'], ['‰', '±']];
  write('lineas-caracteres', inPage(`
    const TEMPLATES = ${JSON.stringify(TEMPLATES)}, out = [], tool = new Intl.v8BreakIterator('en', { type: 'line' });
    for (let c = 0xa0; c < 0x110000; c++) {
      if (c >= 0xd800 && c < 0xf900) continue;
      const x = String.fromCodePoint(c);
      if (!/\\p{Assigned}/u.test(x)) continue;
      let value = 0;
      for (const [before, after] of TEMPLATES) {
        tool.adoptText(before + x + after);
        const found = new Set();
        for (let at = tool.first(); at !== -1; at = tool.next()) found.add(at);
        value = value * 4 + (found.has(before.length) ? 2 : 0) + (found.has(before.length + x.length) ? 1 : 0);
      }
      const last = out.at(-1);
      if (last && last[2] === value && last[1] === c - 1) last[1] = c; else out.push([c, c, value]);
    }
    return out;`));
}

// ------------------------------------------------------------------ bidi: en qué orden se ven los caracteres de una línea
{
  const LEFT = [...'abAB'], RIGHT = [...'אבגשתהרדז'], ARABIC = [...'دذرزو'], DIGITS = [...'123', '٣', '٤'];
  const NEUTRAL = [...' .,:;-+/%$#()[]{}<>«»!?&*='], MARKS = ['\u200e', '\u200f', '\u061c'];
  const EXPLICIT = ['\u202a', '\u202b', '\u202d', '\u202e', '\u202c', '\u202c', '\u2066', '\u2067', '\u2068', '\u2069', '\u2069'];
  const real = ['שלום world, 123.', 'ab (אב) cd', 'אב (ab) גד', 'car means \u202eCAR\u202c.', 'he said "\u2067car MEANS CAR\u2069"', 'טלפון: 03-1234567', 'المتجر: 50% (خصم)', 'א-1 ב-2', '1-2-3 א 4/5',
    'אב, 1.5$ x [ג{d}ה]', 'https://דוגמה.co.il/נתיב?a=1', 'C++ הוא שפה', '<b>אב</b>'];
  const pools = [[...LEFT, ...RIGHT, ...DIGITS, ...NEUTRAL], [...LEFT, ...RIGHT, ...ARABIC, ...DIGITS, ...NEUTRAL, ...MARKS], [...LEFT, ...RIGHT, ...ARABIC, ...DIGITS, ...'().,-  $', ...EXPLICIT]];
  const cases = [];
  for (const dir of ['ltr', 'rtl', 'auto']) {
    for (const text of real) cases.push([text, dir]);
    for (let i = 0; i < 2000; i++) cases.push([some(pools[i % 3], 2 + below(18)), dir]);
  }
  const order = inPage(`
    const cases = ${JSON.stringify(cases)}, out = [];
    const style = document.createElement('style');
    style.textContent = 'div { white-space: pre; width: max-content; font: 16px Arial; unicode-bidi: isolate } .auto { unicode-bidi: plaintext }';
    document.head.append(style);
    const divs = cases.map(([text, dir]) => {
      const div = document.createElement('div');
      if (dir === 'auto') div.className = 'auto'; else div.dir = dir;
      div.textContent = text;
      document.body.append(div);
      return div;
    });
    return divs.map((div, k) => {
      const range = document.createRange(), places = [];
      [...cases[k][0]].forEach((c, i) => {
        range.setStart(div.firstChild, i);
        range.setEnd(div.firstChild, i + 1);
        const box = range.getBoundingClientRect();
        if (box.width > 0) places.push([box.left + box.width / 2, i]);
      });
      return places.sort((a, b) => a[0] - b[0]).map((p) => p[1]);
    });`);
  write('bidi-orden', cases.map(([text, dir], i) => [text, dir, order[i]]));
}
