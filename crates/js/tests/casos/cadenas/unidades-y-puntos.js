const s = 'a\u{1F600}b\ud83d';
console.log(
  s.length,
  s.charCodeAt(1),
  s.charCodeAt(2),
  s.codePointAt(1),
  s.codePointAt(2),
  s.codePointAt(4),
  JSON.stringify([...s]),
  s.isWellFormed(),
  JSON.stringify(s.toWellFormed()),
  'ok'.isWellFormed(),
  '\udc00\ud800'.toWellFormed().split('').map(c => c.charCodeAt(0).toString(16)),
);
console.log(
  String.fromCharCode(72, 105, 0x1F600, 65536 + 65, -1, NaN).split('').map(c => c.charCodeAt(0)),
  String.fromCodePoint(72, 0x1F600, 0x10ffff).length,
  String.fromCharCode(),
  String.fromCodePoint(),
);
for (const v of [
  -1, 1.5, 0x110000, NaN, 'x', Infinity,
]) try { String.fromCodePoint(v); } catch (e) { console.log(e.name, e.message); }
console.log(String.raw`a\n${1}\u0041${2}`, String.raw({ raw: 'xyz' }, 0, 1, 2), String.raw({ raw: ['a', 'b'] }), String.raw({
  raw: { length: 2, 0: 'p', 1: 'q' },
}, '-'), String.raw({ raw: [] }, 1));
console.log('\x41\u0042\u{43}\103\0'.length, '\
continúa', 'a\'b"c`d', "\v\f\b\t".split('').map(c => c.charCodeAt(0)), '\a\q\-');
console.log(
  'abc'[1],
  'abc'['1'],
  'abc'[5],
  'abc'[-1],
  'abc'['01'],
  'abc'.length,
  1 in Object('abc'),
  5 in Object('abc'),
  Object.keys('ab'),
  Object.getOwnPropertyNames('ab'),
  Object.getOwnPropertyDescriptor('ab', 0),
  Object.getOwnPropertyDescriptor('ab', 'length'),
);
