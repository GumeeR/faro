// `==`, `===` y `Object.is` para todas las parejas.
const o = { valueOf: () => 1 };
const values = [
  0, -0, 1, NaN, '', '0', '1', 'a', ' 1 ', '0x1', true, false, null, undefined, 0n, 1n, 2n ** 64n,
  18446744073709551616, '18446744073709551616', Symbol.iterator, o, [], [1], ['a'], new String('a'), Object(1n),
  Object(Symbol.iterator),
];
for (const a of values) console.log(
  values.map(b => (a == b ? '=' : '.') + (a === b ? '=' : '.') + (Object.is(a, b) ? '=' : '.')).join(' '),
);
console.log([NaN].includes(NaN), [NaN].indexOf(NaN), [-0].includes(0), new Set([0, -0, NaN, NaN]).size);
console.log(
  null == 0, null >= 0, undefined == 0, undefined >= undefined, null == false, '' == 0, '\n' == 0, [] == '', [[]] == 0,
  [null] == '', [undefined] == 0,
);
const document = undefined;
console.log(document == null, document === null, void 0 === undefined);
