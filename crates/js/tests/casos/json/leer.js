// `JSON.parse`: lo que se admite, lo que no y dónde dice que está el error.
const show = (text) => {
  try { console.log(JSON.stringify(text).slice(0, 80), '→', JSON.parse(text)); } catch (e) {
    console.log(JSON.stringify(text).slice(0, 80), '!', e.name, e.message);
  }
};
const good = [
  'null',
  'true',
  ' false ',
  '0',
  '-0',
  '1.5',
  '-1.5e3',
  '1E+2',
  '1e-2',
  '""',
  '"a"',
  '"\\u0041\\n\\t\\"\\\\\\/\\b\\f\\r"',
  '"\\ud83d\\ude00"',
  '"\\ud800"',
  '[]',
  '[1,2,[3]]',
  '{}',
  '{"a":1,"b":{"c":[]}}',
  '\n\t\r {"a" : [ 1 , 2 ] } \n',
  '{"a":1,"a":2}',
  '{"__proto__":1}',
  '{"1":1,"0":2,"b":3}',
  '123456789012345678901234567890',
  '1e400',
  '"\u2028"',
  '"é€😀"',
  '{"":0}',
  '1e-400',
];
good.forEach(show);
const bad = [
  '',
  ' ',
  'undefined',
  'nul',
  'nulll',
  'True',
  '01',
  '1.',
  '.5',
  '+1',
  '1e',
  '1e+',
  '-',
  '--1',
  '0x10',
  'NaN',
  'Infinity',
  "'a'",
  '"',
  '"a',
  '"\n"',
  '"\t"',
  '"\\x41"',
  '"\\u12"',
  '"\\u12g4"',
  '"\\"',
  '[',
  '[1',
  '[1,',
  '[1,]',
  '[,1]',
  '[1 2]',
  '[1}',
  ']',
  '{',
  '{a:1}',
  "{'a':1}",
  '{"a"}',
  '{"a":}',
  '{"a":1',
  '{"a":1,',
  '{"a":1,}',
  '{"a" 1}',
  '{,}',
  '{"a":1 "b":2}',
  '{1:2}',
  '1 2',
  '{}{}',
  '[]]',
  '// x',
  '/* x */ 1',
  '\u00a01',
  '\ufeff1',
  '1,',
  'tru',
  '"a"b',
  '[1,\n2,\n x]',
  '{"clave larguísima que no cabe en el mensaje": "valor muy largo también", mal}',
  '[1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,x,21,22,23,24,25,26,27,28,29,30]',
  '\0',
  '[\u0001]',
];
bad.forEach(show);
for (const x of [
  undefined, null, 5, true, {}, [], ['1'], [[1]], { toString: () => '[7]' },
]) try { console.log(JSON.parse(x)); } catch (e) { console.log(e.name, e.message); }
try { JSON.parse(Symbol()); } catch (e) { console.log(e.name, e.message); }
const o = JSON.parse('{"__proto__":{"x":1},"y":2}');
console.log(
  Object.keys(o),
  o.x,
  Object.getPrototypeOf(o) === Object.prototype,
  Object.getOwnPropertyDescriptor(o, 'y'),
);
console.log(
  Object.is(JSON.parse('-0'), -0),
  JSON.parse('[1e3,0.1,1e-7,5e-324,1.7976931348623157e308,9007199254740993]'),
  JSON.parse('"' + 'x'.repeat(5) + '"').length,
);
let deep = '['.repeat(2000) + ']'.repeat(2000), n = 0;
for (let x = JSON.parse(deep); x.length; x = x[0]) n++;
console.log(n);
const big = JSON.parse(JSON.stringify(Array.from({ length: 3000 }, (_, i) => ({
  id: i, s: 'texto ' + i, n: [i / 7, null, true],
}))));
console.log(big.length, big[2999], big.reduce((a, x) => a + x.n[0], 0));
const round = v => JSON.stringify(JSON.parse(JSON.stringify(v))) === JSON.stringify(v);
console.log([1, 'a\u0000\ud800', [[], {}], { a: { b: [null] } }, 0.1, 1e100, 'ñ'].map(round).join());
