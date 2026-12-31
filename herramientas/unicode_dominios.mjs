#!/usr/bin/env node
// Genera crates/url/tests/datos/dominios.json: qué hace Chromium con nombres de servidor en todas las escrituras.
//
//   node herramientas/unicode_dominios.mjs
//
// No vale Node: aplica la regla Bidi etiqueta a etiqueta y casi no mira los caracteres de unión, y en eso se aparta de la norma.
import { execFileSync } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

let seed = 20261229;
const random = () => { seed = (seed + 0x6d2b79f5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 2 ** 32; };
const below = (n) => Math.floor(random() * n);
const pick = (list) => list[below(list.length)];

const LATIN = [...'abcxyz019-ñéßÑœ'], HEBREW = [...'אבגש', '\u05b7'], ARABIC = [...'ابجدش٣٤۵', '\u0651'], EUROPEAN = [...'αβςΣжЯé', '\u0301'];
const ASIAN = [...'漢字かナー가ー。．', '々'], INDIAN = ['क', 'ष', '\u094d', '\u200d', '\u200c', 'ก', 'ä'], ODD = [...'①ﬁ²Ａ＿_~!\u00ad\u200b\u2060☃😀⒈', '\u0378'];
const pools = [LATIN, [...HEBREW, ...'a1-2'], [...ARABIC, ...'1-', '\u200c'], [...HEBREW, ...ARABIC, ...LATIN], [...LATIN, ...EUROPEAN], ASIAN, INDIAN, [...LATIN, ...ODD], HEBREW, ARABIC];
const label = () => Array.from({ length: 1 + below(5) }, () => pick(pool)).join('');
let pool;
const hosts = ['faß.de', 'βόλος.com', 'xn--fa-hia.de', 'xn--mgbh0fb.com', 'אב1.com', '1אב.com', 'אב.1com', 'אב.com1', 'אב.-a', 'אב..com', 'אב.', 'а.рф', 'España.ES', '日本語。ＪＰ', 'xn--4dbcagdahymbxekheh6e0a7fei0b.il', 'نامه\u200cای.ir', 'क्\u200dष.in', '１.２.３.４', '…a', '﹒a', '℀.com', '㏇b', 'a.xn--4db'];
while (hosts.length < 5000) {
  pool = pick(pools);
  const parts = Array.from({ length: 1 + below(3) }, () => { if (random() < 0.3) pool = pick(pools); return label(); });
  hosts.push(parts.join('.'));
}
const here = dirname(fileURLToPath(import.meta.url));
const page = `<!DOCTYPE html><meta charset="utf-8"><script>const hosts = ${JSON.stringify(hosts)}</script>`;
const question = `JSON.stringify(hosts.map((host) => { try { return new URL('http://' + host + '/').hostname } catch { return null } }))`;
const answers = JSON.parse(JSON.parse(execFileSync('node', [join(here, 'oraculo.mjs'), 'evaluar', '-', question], { input: page, maxBuffer: 1 << 26 })));
const rows = hosts.map((host, i) => [host, answers[i]]);
const file = join(here, '../crates/url/tests/datos/dominios.json');
writeFileSync(file, '[\n' + rows.map((r) => JSON.stringify(r)).join(',\n') + '\n]\n');
console.log(rows.filter((r) => r[1] === null).length, 'rechazados de', rows.length);
