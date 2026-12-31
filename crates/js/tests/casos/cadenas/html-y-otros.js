console.log(
  'x'.anchor('a"b'), 'x'.big(), 'x'.blink(), 'x'.bold(), 'x'.fixed(), 'x'.fontcolor('red'), 'x'.fontsize(7),
  'x'.italics(), 'x'.link('u'), 'x'.small(), 'x'.strike(), 'x'.sub(), 'x'.sup(),
);
console.log(escape('añ日 +/@*_-.'), unescape('%u65E5%F1%zz%u12'), escape(''), unescape('%41%u0041%'));
console.log(
  encodeURIComponent('a b&c=ñ/日?😀#!\'()*~'),
  encodeURI('http://x.y/a b?c=ñ&d=[1]#é%20'),
  decodeURIComponent('%F0%9F%98%80%20%C3%B1'),
  decodeURI('%41%2F%3F%23%C3%B1'),
  encodeURIComponent(''),
  decodeURIComponent('a+b'),
);
for (const f of [
  () => encodeURIComponent('\ud800'),
  () => encodeURI('a\udc00'),
  () => decodeURIComponent('%'),
  () => decodeURIComponent('%E0%A4'),
  () => decodeURIComponent('%C0%80'),
  () => decodeURIComponent('%ED%A0%80'),
  () => decodeURI('%zz'),
  () => decodeURIComponent('%F8%80%80%80'),
]) try { console.log(f()); } catch (e) { console.log(e.name, e.message); }
console.log(Object.getOwnPropertyNames(String.prototype).filter(n => ![
  'normalize', 'localeCompare',
].includes(n)).join());
console.log([
  'charAt', 'slice', 'replace', 'padEnd', 'at', 'concat', 'split', 'codePointAt',
].map(m => m + ''[m].length).join());
