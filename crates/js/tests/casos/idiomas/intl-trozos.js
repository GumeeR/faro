// `Intl.Segmenter`.
const intentar = (f) => { try { const r = f(); return typeof r === 'object' && r !== null ? JSON.stringify(r) : String(r); } catch (e) { return String(e); } };
const ver = (...fs) => fs.forEach((f) => console.log(String(f).slice(6), '→', intentar(f)));
const S = (granularity, l = 'es') => new Intl.Segmenter(l, { granularity });
const textos = [
  '', 'hola', 'n\u0303u 👨‍👩‍👧 🇪🇸🇫🇷 e\u0301', '\r\n\n', '\ud83d', '\ud83d\u0301x', 'a\udc00\ud800b', 'Hola, ¿qué tal? Bien. ¡Adiós!', 'El Sr. Pérez vive en EE.UU. desde 1.990. Es feliz.', 'www.x.com dijo: «No.» Y se fue… sin más',
  'Uno.\nDos.\r\nTres\u2029Cuatro', 'can\'t 3,14 a_b naïve', '«¿Sí?» preguntó. (No.) "Ya." fin', 'Ver pág. 5. Luego. 7 días', 'a.b. C.d! e?! F... g... H', '1. 2. 3. a', '. . .', '日本。中国！한국어. 끝',
];
for (const g of ['grapheme', 'word', 'sentence']) {
  const s = S(g);
  console.log(JSON.stringify(s.resolvedOptions()));
  for (const t of textos) {
    if (g === 'word' && t.includes('日')) continue; // ICU parte las palabras chinas y japonesas con un diccionario.
    const trozos = s.segment(t);
    console.log(JSON.stringify([...trozos].map((x) => [x.segment, x.index, x.isWordLike])));
    for (let i = -1; i <= t.length; i++) {
      const x = trozos.containing(i);
      const y = [...trozos].find((x) => i >= x.index && i < x.index + x.segment.length);
      if (x?.index !== y?.index || x?.segment !== y?.segment || x?.isWordLike !== y?.isWordLike) console.log('no coincide', i);
    }
  }
}
// Textos hechos al azar, siempre los mismos, con todo lo que las reglas de las frases distinguen.
const piezas = ['.', '. ', '!', '? ', ' ', 'a', 'B', '漢', '7', ',', ';', ')', '«', '"', '\n', '\r', '\u0301', '\u00ad', '$', '\u00a0', '…', 'ა', 'ǅ', '\u0600', '\u2028', '👍', '\u200d'];
let semilla = 7;
const azar = (n) => (semilla = (semilla * 48271) % 2147483647) % n;
const frases = S('sentence');
for (let i = 0; i < 300; i++) {
  let t = '';
  for (let j = 0; j < 14; j++) t += piezas[azar(piezas.length)];
  console.log([...frases.segment(t)].map((x) => x.index).join());
}
const s = S('word'), trozos = s.segment('uno dos');
const it = trozos[Symbol.iterator]();
console.log(Object.keys(trozos.containing(0)).join(), Object.keys(S('grapheme').segment('a').containing()).join(), JSON.stringify(it.next()), [...it].length, JSON.stringify(it.next()));
ver(
  () => [...S().segment()].length, () => [...S().segment(null)].length, () => S().segment(Symbol()), () => S().segment('abc').containing('1'), () => S().segment('abc').containing(1.9), () => S().segment('abc').containing(-0.5), () => S().segment('abc').containing(NaN), () => S().segment('abc').containing(3), () => S().segment('abc').containing(1n), () => S().segment('abc').containing(Infinity),
  () => trozos.containing.call({}), () => trozos[Symbol.iterator].call({}), () => it.next.call({}), () => s.segment.call({}, 'a'), () => S('x'), () => new Intl.Segmenter('pt-BR-u-nu-thai').resolvedOptions(),
);
