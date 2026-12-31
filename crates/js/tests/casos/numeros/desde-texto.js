// `Number(texto)`, `parseFloat` y `parseInt` sobre entradas difíciles.
const show = x => (Object.is(x, -0) ? '-0' : String(x));
const texts = ['', ' ', '\n\t', '0', '-0', '+0', '1', ' 1 ', '1 2', '1.', '.1', '.', '-.5', '+.5e1', '1e3', '1E+3', '1e-3', '1e', '1e+', 'e1', '0x10', '0X1f', '-0x10', '0x', '0b11', '0B2', '0o17', '0o8', '017', '08', '1_000', '1n',
  'Infinity', '-Infinity', '+Infinity', 'infinity', 'Infinityx', 'NaN', '1px', '12.34.56', '\u00a01\u3000', '\ufeff7', '\u200b7', '1,5', '--1', '+-1', '1e1000', '-1e1000', '1e-1000', '0.0000001', '1e21', '123456789012345680000',
  '9007199254740993', '9007199254740992.5', '0.1e1', '00.5', '1.7976931348623157e308', '1.7976931348623159e308', '4.9e-324', '2.4703282292062327e-324', '2.4703282292062328e-324', '\u0661', '1\u0000', 'null', 'true', '[]', '٣'];
for (const s of texts) console.log(
  JSON.stringify(s),
  show(Number(s)),
  show(parseFloat(s)),
  show(parseInt(s)),
  show(+s === Number(s) || Number.isNaN(+s)),
);
for (const [s, r] of [
  ['ff', 16],
  ['0xff', 16],
  ['0xff', 0],
  ['ff', 10],
  ['z', 36],
  ['Z', 36],
  ['10', 2],
  ['12', 2],
  ['2', 2],
  ['10', 1],
  ['10', 37],
  ['10', 0],
  ['10', NaN],
  ['10', '8'],
  ['10', 2.9],
  ['10', 2 ** 32 + 2],
  ['10', -4294967294],
  ['0b1', 2],
  ['-0', 10],
  ['-ff', 16],
  ['1e3', 10],
  ['123abc', 10],
  ['900719925474099267n', 10],
  ['11111111111111111111111111111111111111111111111111111111', 2],
  ['zzzzzzzzzzzzzzzzzzzz', 36],
])
  console.log(s, r, show(parseInt(s, r)));
console.log(parseInt(null, 36), parseInt('Infinity', 36), parseInt(0.0000005), parseInt(1e21), parseInt([15, 2]), parseInt({
  toString: () => '42x',
}), parseInt(), parseFloat());
console.log(
  parseInt === Number.parseInt, parseFloat === Number.parseFloat, isNaN('x'), Number.isNaN('x'), isFinite('5'),
  Number.isFinite('5'), isFinite(null), isNaN(undefined), isNaN({}),
);
for (const digits of [15, 16, 17, 18, 20, 30]) {
  const s = '0.' + '123456789'.repeat(4).slice(0, digits);
  console.log(digits, Number(s), Number(s + 'e10'), Number(s + 'e-300'));
}
console.log([
  '1e22',
  '1e23',
  '8.41e21',
  '9.5367431640625e-7',
  '5e-324',
  '1.0000000000000002',
  '1.00000000000000011102230246251565404236316680908203125',
  '1.00000000000000011102230246251565404236316680908203124',
  '1.00000000000000011102230246251565404236316680908203126',
].map(Number).join(' '));
console.log(
  Number('1' + '0'.repeat(400)),
  Number('0.' + '0'.repeat(400) + '1'),
  Number('1' + '0'.repeat(400) + 'e-400'),
  Number('0.' + '0'.repeat(400) + '1e401'),
);
console.log(
  0.1 + 0.2, 1 / 3, 100 * 1.1, 1.15.toFixed(1), 5e-7, 123e-20, 1.5e300 * 1.5e300, 0.000001, 0.0000001, 1e21, 1e20,
  -1e-7,
);
