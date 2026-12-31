const texts = [
  '', ' ', '\t\n\r 7 \u00a0\ufeff', '0', '-0', '+0', '007', '1.5', '.5', '5.', '.', '-.5', '1e3', '1E+3', '1e-3', '1e',
  'e1', '1e1000', '-1e1000', '1e-400', '0x10', '0X1f', '0b11', '0o17', '-0x10', '0x', '0xg', '1 2', '1,5', 'Infinity',
  '+Infinity', '-Infinity', 'INFINITY', 'NaN', '1n', '١', '１', '0.1e1', '1__0', '9007199254740993', '0.1',
  '1.7976931348623157e308', '1.7976931348623159e308', '5e-324', '2e-324', '3e-324', '123456789012345678901234567890',
  '0.000001', '0.0000001', '\u200b1', '--1', '+-1', '0x1p3', '1e5.5',
];
for (const t of texts) {
  const n = Number(t);
  console.log(
    JSON.stringify(t), Object.is(n, -0) ? '-0' : n, parseFloat(t), parseInt(t), parseInt(t, 16), parseInt(t, 2),
  );
}
console.log(
  Number(), Number(undefined), Number(null), Number(true), Number([]), Number([5]), Number([1, 2]), Number({}),
  Number(10n), Number(2n ** 70n), Number(new Date_()), Number(() => 1),
);
console.log(
  parseInt('123abc'), parseInt('0x'), parseInt(' -42px'), parseInt('9'.repeat(30)), parseInt('z', 36),
  parseInt('10', 1), parseInt('10', 37), parseInt('10', 0), parseInt('0x10', 10), parseInt('0x10', 16),
  parseInt('0b1'), parseInt(0.0000005), parseInt(null, 36), parseInt('1e3'), parseInt(1e21), parseInt('-0'),
  parseInt('10', 4294967298),
);
console.log(
  parseFloat('3.14abc'), parseFloat('-.5e-2x'), parseFloat('1.2.3'), parseFloat('1e+'), parseFloat('Infinityx'),
  parseFloat('-Infinity'), parseFloat('0x10'), parseFloat('$1'), parseFloat('\n 1'), parseFloat('1_0'),
  1 / parseFloat('-0'),
);
function Date_() { this.valueOf = () => 5; }
