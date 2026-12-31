for (const s of [
  'abc', 'ABC', 'ñÑáÁüÜ', 'ß', 'ẞ', 'İ', 'ı', 'ΑΣ', 'ΑΣ.', 'ΣΑΣ Σ', 'ﬁ', 'ŉ', 'ǰ', 'Ǆǅǆ', '𐐀𐐨', 'ÿ', 'µ', '1a!', 'ա',
  'և', 'ⅷ', 'ⓐ', '\ud800a\udc00B', '',
]) console.log(JSON.stringify([
  s,
  s.toUpperCase(),
  s.toLowerCase(),
  s.toUpperCase().length,
  s.toLowerCase().length,
  s.toLocaleUpperCase() === s.toUpperCase(),
]));
console.log('X'.repeat(3).toLowerCase(), 'aB'.toUpperCase() === 'AB', String.prototype.toUpperCase.call(true), String.prototype.toLowerCase.call({
  toString: () => 'QQ',
}));
for (const v of [null, undefined]) try { ''.toUpperCase.call(v); } catch (e) { console.log(e.message); }
