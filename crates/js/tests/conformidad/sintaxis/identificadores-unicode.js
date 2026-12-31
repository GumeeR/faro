prueba('letras de cualquier alfabeto', () => {
  const año = 1, Ωmega = 2, 变量 = 3, имя = 4, ª = 5, ℘ = 6, ゛ = 7, 𝒳 = 8, 𠮷 = 9;
  log(año, Ωmega, 变量, имя, ª, ℘, ゛, 𝒳, 𠮷);
});
prueba('detrás del primero valen marcas, cifras y conectores', () => {
  const a\u0301 = 1, a١ = 2, a‿b = 3, a\u200d = 4, a\u200c = 5, a·b = 6;
  log(a\u0301, a١, a‿b, a\u200d, a\u200c, a·b);
});
prueba('no se normalizan: dos escrituras de é son dos nombres', () => {
  const o = { ['é']: 1, ['e\u0301']: 2 };
  log(o.é, o.e\u0301, Object.keys(o).length);
});
prueba('caracteres que no valen', () => {
  for (const s of ['1a', '٣a', '€', 'a€', '😀', 'a-b c', '\u200da', '©', 'a’b', '²', '°']) log(s, lanza(() => eval('var ' + s)));
});
