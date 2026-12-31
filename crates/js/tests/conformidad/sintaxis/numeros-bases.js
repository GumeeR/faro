prueba('hexadecimal, binario y octal', () => {
  log(0xff, 0XFF, 0xAbC, 0b101, 0B11, 0o17, 0O17, 0x0, 0b0);
});
prueba('octales heredados: empiezan por cero y solo tienen cifras del 0 al 7', () => {
  log(010, 017, 00, 0777, 07);
});
prueba('con un 8 o un 9 dejan de ser octales', () => {
  log(08, 09, 018, 0189, 08.5, 09.25, 0800);
});
prueba('un octal heredado no admite decimales ni exponente', () => {
  for (const s of ['010.5', '08.5', '010e1', '08e1', '010.toFixed()', '08.0.toFixed(1)']) log(s, lanza(() => (0, eval)(s)));
});
prueba('bases mal escritas', () => {
  for (const s of ['0x', '0b', '0b2', '0o8', '0xg', '0b12', '0o18', '0x1.8']) log(s, lanza(() => (0, eval)(s)));
});
prueba('hexadecimales mayores que 2^53 se redondean al par', () => {
  log(0x20000000000001, 0x20000000000003, 0x1fffffffffffff, 0xffffffffffffffff, 0b11111111111111111111111111111111);
});
