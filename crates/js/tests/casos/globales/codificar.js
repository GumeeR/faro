// encodeURIComponent y compañía, escape y unescape.
const t = (name, f) => {
  try { console.log(name, JSON.stringify(f())); } catch (e) { console.log(name, '!', `${e.name}: ${e.message}`); }
};
const ascii = Array.from({ length: 128 }, (_, i) => String.fromCharCode(i)).join('');
for (const f of [encodeURI, encodeURIComponent, escape]) {
  t(f.name, () => f(ascii));
  t(f.name, () => f('ñ€😀\u00ff\u0100\u07ff\u0800\uffff'));
  t(f.name, () => f());
  t(f.name, () => f(null) + f(1.5) + f({}));
}
for (const s of ['\ud800', '\udc00', 'a\ud800b', '\ud83d', '\ude00\ud83d']) {
  t('encodeURI ' + escape(s), () => encodeURI(s));
  t('encodeURIComponent ' + escape(s), () => encodeURIComponent(s));
}
for (const s of [
  '%41',
  '%C3%B1',
  '%E2%82%AC',
  '%F0%9F%98%80',
  '%23%24%26%2B%2C%2F%3A%3B%3D%3F%40',
  '%',
  '%4',
  '%zz',
  '%C3',
  '%C3%41',
  '%C0%80',
  '%E0%80%80',
  '%ED%A0%80',
  '%F4%90%80%80',
  '%F8%88%80%80%80',
  '%80',
  '%FF',
  'a%20b+c',
  '%c3%b1',
  'ñ',
  '%E2%82',
  '%00',
  '%u0041',
  '%25%34%31',
])
  {
    t('decodeURI ' + s, () => decodeURI(s));
    t('decodeURIComponent ' + s, () => decodeURIComponent(s));
    t('unescape ' + s, () => unescape(s));
  }
t('unescape %u', () => unescape('%u20ac%u00f1%u1%uzzzz%u12%d1%D1%'));
const all = Array.from({ length: 0x500 }, (_, i) => String.fromCharCode(i)).join('') + '\u2028\uffff😀';
t(
  'ida y vuelta',
  () => decodeURIComponent(encodeURIComponent(all)) === all && unescape(escape(all)) === all && decodeURI(encodeURI(all)) === all,
);
t('símbolo', () => encodeURIComponent(Symbol()));
t('largo', () => encodeURIComponent('ñ'.repeat(10000)).length);
t('length', () => [encodeURI.length, decodeURI.length, escape.length, unescape.length]);
