// Tratamiento de textos sin expresiones regulares: base64, Huffman, LZ, distancia de edición, justificado, romanos, morse y plantillas.
const B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
const encode = bytes => {
  let out = '';
  for (let i = 0; i < bytes.length; i += 3) {
    const n = bytes[i] << 16 | (bytes[i + 1] ?? 0) << 8 | (bytes[i + 2] ?? 0);
    out += B64[n >> 18] + B64[n >> 12 & 63] + (i + 1 < bytes.length ? B64[n >> 6 & 63] : '=') + (i + 2 < bytes.length ? B64[n & 63] : '=');
  }
  return out;
}, decode = text => {
  const out = [];
  for (let i = 0; i < text.length; i += 4) {
    const [a, b, c, d] = [0, 1, 2, 3].map(k => B64.indexOf(text[i + k])), n = a << 18 | b << 12 | (c & 63) << 6 | d & 63;
    out.push(n >> 16 & 255);
    if (c >= 0) out.push(n >> 8 & 255);
    if (d >= 0) out.push(n & 255);
  }
  return out;
};
for (const s of ['', 'f', 'fo', 'foo', 'foobar', 'ÿþý']) {
  const bytes = [...s].map(c => c.charCodeAt());
  console.log(encode(bytes), String.fromCharCode(...decode(encode(bytes))) === s);
}
const text = 'en un lugar de la mancha de cuyo nombre no quiero acordarme no ha mucho tiempo que vivía un hidalgo de los de lanza en astillero';
const huffman = s => {
  const counts = Object.entries(Object.groupBy(s, c => c)).map(([c, l]) => ({ n: l.length, c }));
  while (counts.length > 1) {
    counts.sort((a, b) => b.n - a.n || (JSON.stringify(a) < JSON.stringify(b) ? -1 : 1));
    const [a, b] = [counts.pop(), counts.pop()];
    counts.push({ n: a.n + b.n, z: a, o: b });
  }
  const codes = {};
  (function walk(n, so) {
    if (n.c !== undefined) codes[n.c] = so; else { walk(n.z, so + '0'); walk(n.o, so + '1'); }
  })(counts[0], '');
  const bits = [...s].map(c => codes[c]).join('');
  let out = '', node = counts[0];
  for (const b of bits) {
    node = b === '0' ? node.z : node.o;
    if (node.c !== undefined) { out += node.c; node = counts[0]; }
  }
  return [bits.length, out === s, Object.keys(codes).length];
};
console.log(...huffman(text));
const lz = s => {
  const out = [];
  for (let i = 0; i < s.length;) {
    let best = 0, from = 0;
    for (let j = Math.max(0, i - 255); j < i; j++) {
      let n = 0;
      while (n < 255 && s[j + n] === s[i + n] && i + n < s.length) n++;
      if (n > best) [best, from] = [n, i - j];
    }
    if (best > 3) { out.push([from, best]); i += best; } else out.push(s[i++]);
  }
  return out;
}, unlz = list => {
  let s = '';
  for (const x of list) if (typeof x === 'string') s += x; else for (let k = 0; k < x[1]; k++) s += s[s.length - x[0]];
  return s;
};
const packed = lz(text.repeat(3) + 'aaaaaaaaaaaaaaaaaaaa');
console.log(packed.length, unlz(packed) === text.repeat(3) + 'a'.repeat(20), JSON.stringify(packed.slice(-3)));
const distance = (a, b) => {
  let row = Array.from({ length: b.length + 1 }, (_, i) => i);
  for (let i = 1; i <= a.length; i++) {
    let before = row[0]++;
    for (let j = 1; j <= b.length; j++) [before, row[j]] = [
      row[j],
      a[i - 1] === b[j - 1] ? before : 1 + Math.min(before, row[j], row[j - 1]),
    ];
  }
  return row.at(-1);
};
console.log(
  distance('kitten', 'sitting'),
  distance('', 'abc'),
  distance('murciélago', 'murcielago'),
  distance('a'.repeat(50), 'b'.repeat(50)),
);
const lcs = (a, b) => {
  const t = Array.from({ length: a.length + 1 }, () => new Array(b.length + 1).fill(''));
  for (let i = 1; i <= a.length; i++) for (let j = 1; j <= b.length; j++) t[i][j] = a[i - 1] === b[j - 1] ? t[i - 1][j - 1] + a[i - 1] : t[i - 1][j].length >= t[i][j - 1].length ? t[i - 1][j] : t[i][j - 1];
  return t[a.length][b.length];
};
console.log(lcs('XMJYAUZ', 'MZJAWXU'), lcs('programación', 'procesamiento'));
const justify = (s, width) => {
  const lines = [[]];
  for (const w of s.split(' ')) {
    const line = lines.at(-1);
    if ([...line, w].join(' ').length > width && line.length) lines.push([w]); else line.push(w);
  }
  return lines.map((line, i) => {
    if (i === lines.length - 1 || line.length === 1) return line.join(' ').padEnd(width) + '|';
    const gaps = line.length - 1, space = width - line.join('').length;
    return line.map(
      (w, k) => w + (k < gaps ? ' '.repeat(Math.floor(space / gaps) + (k < space % gaps ? 1 : 0)) : ''),
    ).join('') + '|';
  }).join('\n');
};
console.log(justify(text, 30));
const roman = n => Object.entries({
  M: 1000, CM: 900, D: 500, CD: 400, C: 100, XC: 90, L: 50, XL: 40, X: 10, IX: 9, V: 5, IV: 4, I: 1,
}).reduce((s, [r, v]) => { while (n >= v) { s += r; n -= v; } return s; }, '');
const unroman = s => [...s].map(c => ({
  M: 1000, D: 500, C: 100, L: 50, X: 10, V: 5, I: 1,
})[c]).reduce((t, v, i, a) => t + (v < (a[i + 1] ?? 0) ? -v : v), 0);
console.log([
  1994, 2026, 3999, 4, 49,
].map(roman).join(), Array.from({ length: 3999 }, (_, i) => i + 1).every(n => unroman(roman(n)) === n));
const words = text.split(' ');
console.log(Object.entries(words.reduce((m, w) => ({
  ...m, [w]: (m[w] ?? 0) + 1,
}), {})).filter(([, n]) => n > 1).sort(([a, x], [b, y]) => y - x || (a < b ? -1 : 1)).map(([w, n]) => w + n).join());
console.log(
  words.map(w => w[0].toUpperCase() + w.slice(1)).join(''),
  [...text].reverse().join('').slice(0, 20),
  words.toSorted((a, b) => b.length - a.length)[0],
);
const caesar = (s, k) => [...s].map(
  c => c >= 'a' && c <= 'z' ? String.fromCharCode((c.charCodeAt() - 97 + k + 26) % 26 + 97) : c,
).join('');
console.log(caesar(text, 3).slice(0, 30), caesar(caesar(text, 7), -7) === text);
const render = (t, data) => {
  let out = '', i = 0;
  for (; ;) {
    const a = t.indexOf('{{', i);
    if (a < 0) return out + t.slice(i);
    const b = t.indexOf('}}', a), key = t.slice(a + 2, b).trim();
    out += t.slice(i, a) + (key.split('.').reduce((o, k) => o?.[k], data) ?? `¿${key}?`);
    i = b + 2;
  }
};
console.log(render('Hola {{ user.name }}, tienes {{n}} mensajes de {{user.friends.0}} y {{ nada.x }}.', {
  user: { name: 'Ana', friends: ['Luis'] },
  n: 3,
}));
const isPalindrome = s => {
  const c = [...s.toLowerCase()].filter(x => x.toUpperCase() !== x);
  return c.every((x, i) => x === c.at(-1 - i));
};
console.log(isPalindrome('Anita lava la tina'), isPalindrome('no lo es'));
const count = {};
for (const c of text) count[c] = (count[c] ?? 0) + 1;
console.log(
  Object.entries(count).sort((a, b) => b[1] - a[1] || (a[0] < b[0] ? -1 : 1)).slice(
    0, 8,
  ).map(e => e.join('')).join(' '),
);
