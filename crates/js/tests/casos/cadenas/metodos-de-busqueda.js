const s = 'la casa azul de la abuela';
for (const [m, ...a] of [
  ['indexOf', 'la'], ['indexOf', 'la', 1], ['indexOf', 'la', -5], ['indexOf', 'zz'], ['indexOf', ''],
  ['indexOf', '', 100], ['indexOf', 'la', '3'], ['lastIndexOf', 'la'], ['lastIndexOf', 'la', 20],
  ['lastIndexOf', 'la', 0], ['lastIndexOf', 'la', -1], ['lastIndexOf', ''], ['lastIndexOf', '', 3],
  ['lastIndexOf', 'la', NaN], ['includes', 'azul'], ['includes', 'azul', 9], ['includes', ''], ['startsWith', 'la'],
  ['startsWith', 'casa', 3], ['startsWith', '', 99], ['endsWith', 'abuela'], ['endsWith', 'azul', 12],
  ['endsWith', ''], ['at', 0], ['at', -1], ['at', 99], ['charAt', 3], ['charAt', -1], ['charCodeAt', 3],
  ['charCodeAt', 99], ['codePointAt', 3], ['codePointAt', 99],
]) console.log(m, JSON.stringify(a), s[m](...a));
console.log(
  'undefined'.indexOf(), 'null'.includes(null), 'a1b'.indexOf(1), 'xx'.lastIndexOf('xx', 0), ''.indexOf(''),
  ''.lastIndexOf('', 5), 'aaa'.lastIndexOf('aa'), 'ñandú'.indexOf('ú'), '日本語'.indexOf('語'), 'a日'.indexOf('a'),
  'abc'.indexOf('日'),
);
const big = 'ab'.repeat(50000) + 'c';
console.log(
  big.indexOf('c'),
  big.indexOf('abc'),
  big.lastIndexOf('ab'),
  big.indexOf('ba'),
  big.includes('cc'),
  ('a'.repeat(30000) + 'b').indexOf('a'.repeat(15000) + 'b'),
);
