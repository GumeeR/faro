const s = '0123456789';
const pairs = [
  [], [2], [2, 5], [5, 2], [-3], [-3, -1], [2, -2], [NaN, 3], [0, 100], [100], [undefined, 3], [3, undefined],
  [3, null], ['2', '4'], [1.9, 3.9], [-100, 2], [Infinity], [-Infinity, 1],
];
for (const p of pairs) console.log(JSON.stringify(p), s.slice(...p), '|', s.substring(...p), '|', s.substr(...p));
console.log(
  'a,b,,c'.split(','), 'a,b,,c'.split(',', 2), 'abc'.split(''), 'abc'.split(), ''.split(''), ''.split(','),
  'abc'.split('', 2), 'a,b'.split(undefined), 'a,b'.split(',', 0), 'aXbXc'.split('X', -1), 'null'.split(null),
  '😀b'.split(''), 'ab'.split('ab'), 'a1b1c'.split(1), 'a,b'.split(',', undefined), 'a,b'.split(',', NaN),
);
console.log(
  [...'a😀b'],
  'a😀b'.length,
  Array.from('ñ日😀').map(c => c.codePointAt(0).toString(16)),
  'x'.concat(1, null, undefined, [2, 3], {}),
  'abc'.concat(),
);
console.log(
  '  \t\u00a0\ufeff x y \n\u2029'.trim().length,
  '[' + '  a '.trimStart() + ']',
  '[' + ' a  '.trimEnd() + ']',
  String.prototype.trimLeft.name,
  String.prototype.trimRight === String.prototype.trimEnd,
  '\u200b x'.trim().length,
  '\u180e'.trim().length,
);
