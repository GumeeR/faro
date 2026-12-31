prueba('caracteres que separan', () => {
  const ok = [];
  for (const c of ['\t', '\v', '\f', ' ', '\u00a0', '\ufeff', '\u1680', '\u2000', '\u2009', '\u202f', '\u205f', '\u3000'])
    ok.push(c.charCodeAt(0).toString(16) + ':' + lanza(() => eval('var' + c + 'w' + c + '=' + c + '1; w')));
  log(ok);
});
prueba('caracteres que parecen espacios y no lo son', () => {
  for (const c of ['\u0085', '\u180e', '\u200b', '\u200c', '\u2060', '\0']) log(c.charCodeAt(0).toString(16), lanza(() => eval('1 +' + c + '1')));
});
prueba('la marca de orden de bytes al principio y en medio', () => {
  log(eval('\ufeff1'), eval('1\ufeff+\ufeff1'));
});
prueba('los mismos caracteres cuentan para trim y Number', () => {
  log('\ufeff\u3000x\u00a0\v'.trim(), Number('\u2003 12 \u2029'), Number('\u180e1'), '\u200bx'.trim().length);
});
