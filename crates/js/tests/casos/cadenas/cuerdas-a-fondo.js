// Textos hechos a trozos: todas las operaciones dan lo mismo que con un texto escrito de una vez.
let left = '', right = '', both = '';
for (let i = 0; i < 3000; i++) { left += i % 10; right = (i % 7) + right; both = (i % 3) + both + (i % 5); }
const flat = Array.from({ length: 3000 }, (_, i) => i % 10).join('');
console.log(
  left === flat, left.length, right.length, both.length, left == flat, left < flat, left <= flat,
  Object.is(left, flat),
);
console.log(
  left[2999], left.at(-1), left.charCodeAt(1234), both.slice(2995, 3005), right.indexOf('6543210'),
  left.lastIndexOf('789'), left.includes('90123'),
);
const map = new Map([[left, 'cuerda']]), object = { [left]: 'clave' };
console.log(map.get(flat), object[flat], new Set([left, flat, left + '', flat + '']).size);
console.log((left + right).length, (left + right).split('0').length, [
  ...(left + 'ñ' + right),
].length, (left + '😀' + right).codePointAt(3000).toString(16));
let wide = 'é'; for (let i = 0; i < 100; i++) wide = wide + (i % 2 ? '日' : 'a') + wide.slice(-3);
console.log(
  wide.length, wide.slice(0, 12), wide.toUpperCase().length, wide.replaceAll('日', '').length,
  encodeURIComponent(wide).length,
);
let half = '\ud83d'; half += '\ude00';
console.log(half, half.length, half === '😀', [...half].length, ('\ud83d' + '\ude00' + '\ud83d').isWellFormed());
console.log(
  +('1' + '2' + '.5'),
  parseInt('0x' + 'ff'),
  Number('1e' + '3'),
  isNaN('1' + 'x'),
  JSON.parse('[' + left.slice(0, 5).split('').join(',') + ']'),
);
let doubled = 'ab'; for (let i = 0; i < 20; i++) doubled += doubled;
console.log(
  doubled.length, doubled[2 ** 20 + 1], doubled.slice(-4), doubled.indexOf('ba'), doubled.endsWith('abab'),
  doubled === 'ab'.repeat(2 ** 20),
);
const words = []; for (let i = 0; i < 500; i++) words.push('palabra' + i + (i % 3 ? ' ' : '\n'));
const text = words.reduce((a, b) => a + b);
console.log(
  text.length,
  text.split('\n').length,
  text.split(' ').length,
  text.trimEnd().length,
  text.toUpperCase().slice(0, 12),
  text.split('').reverse().join('').slice(0, 12),
);
let hash = 0; for (let i = 0; i < text.length; i++) hash = (Math.imul(hash, 33) ^ text.charCodeAt(i)) | 0;
console.log(hash, [...text].filter(c => c === 'a').length);
let prefix = ''; const all = []; for (const c of 'abcdef') { prefix += c; all.push(prefix); }
console.log(all, all.map(s => s.length), all[2] + all[1], all[5].substring(2, 4) + all[0]);
const shared = 'compartido'; const a = shared + '1', b = shared + '2'; const c = a + b; const d = c + a;
console.log(a, b, c, d, c.slice(0, 10) === shared, d.slice(-11) === a, [d, c, b, a].sort());
let mixed = 'latin'; mixed += 'ÿ'; mixed += 'Ā'; mixed += 'fin';
console.log(
  mixed,
  mixed.length,
  mixed.split('').map(ch => ch.charCodeAt(0)),
  mixed === 'latinÿĀfin',
  mixed.slice(0, 6) === 'latinÿ',
  'x' + mixed.slice(0, 5) === 'xlatin',
);
let numbers = ''; for (const v of [1, -0, 1.5, null, undefined, true, 2n, [1, 2], {}, NaN]) numbers += v;
console.log(numbers); numbers += numbers.length; console.log(numbers.endsWith('NaN' + (numbers.length - 2)));
const parts = []; let cut = left; while (cut) { parts.push(cut.slice(0, 700)); cut = cut.slice(700); }
console.log(parts.length, parts.join('') === left, parts.map(p => p.length));
const deep = Array.from({ length: 40000 }, (_, i) => String.fromCharCode(97 + (i % 26))).reduceRight(
  (acc, ch) => ch + acc, '',
);
console.log(deep.length, deep.slice(0, 5), deep.slice(-5), deep.charAt(20000), deep.indexOf('xyza', 30000));
