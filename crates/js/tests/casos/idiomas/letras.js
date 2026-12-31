// `normalize`, y mayúsculas y minúsculas según el idioma.
const probar = (f) => { try { console.log(String(f).slice(6), '→', f()); } catch (e) { console.log(String(f).slice(6), '→', String(e)); } };
const ver = (t) => [...t].map((c) => c.codePointAt(0).toString(16)).join(' ');
const textos = ['', 'abc', 'é', 'e\u0301', 'ñ', 'a\u0323\u0307', 'a\u0307\u0323', 'ﬁ', '①', 'Å', '\u212b', '한글', '\u1112\u1161\u11ab', 'ﷺ', '㌀', '\u0344', 'ǆ', '\u0958', '\ud834\udd5e', '\ud800', 'e\ud800\u0301', 'e\u0301\udc00é', '\u0301', 'ｶﾞ', '½', '\u00a0', '…'];
for (const t of textos) console.log(ver(t), '|', ['NFC', 'NFD', 'NFKC', 'NFKD'].map((f) => ver(t.normalize(f))).join(' | '), t.normalize() === t.normalize('NFC'));
console.log('ﷺ'.repeat(50000).normalize('NFKD').length, ('e\u0301'.repeat(50000) + 'x').normalize().length);
probar(() => 'a'.normalize('x'));
probar(() => 'a'.normalize(null));
probar(() => 'a'.normalize('nfc'));
probar(() => 'a'.normalize(undefined));
probar(() => 'a'.normalize({ toString: () => 'NFD' }));
probar(() => 'é'.normalize(['NFD']).length);
probar(() => String.prototype.normalize.call(undefined));
probar(() => String.prototype.normalize.call(12));
probar(() => 'a'.normalize(Symbol()));

for (const idioma of [undefined, 'es', 'tr', 'az', 'lt', 'el', 'nl', 'tr-TR', 'TR', 'tur', 'tr-u-nu-latn', [], ['tr'], ['es', 'tr'], ['zz', 'tr'], 5, { length: 1, 0: 'tr' }])
  console.log(idioma, ['I', 'İ', 'I\u0307', 'IJ', 'Ì', 'ΑΣ', 'Hola I', '\ud800I'].map((t) => ver(t.toLocaleLowerCase(idioma))).join(' | '), '//', ['i', 'ı', 'i\u0307', 'ij', 'ß', 'άέ', 'ΐ', 'Άνθρωπος', 'ì'].map((t) => ver(t.toLocaleUpperCase(idioma))).join(' | '));
probar(() => 'I'.toLocaleLowerCase('tr-'));
probar(() => 'I'.toLocaleLowerCase(null));
probar(() => 'I'.toLocaleLowerCase(['tr', 5]));
probar(() => 'I'.toLocaleLowerCase([{}]));
probar(() => String.prototype.toLocaleUpperCase.call(null));
probar(() => String.prototype.toLocaleLowerCase.call(['A', 'I'], 'tr'));
