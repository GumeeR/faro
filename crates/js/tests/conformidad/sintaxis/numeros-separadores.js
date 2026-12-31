prueba('el guion bajo separa cifras en todas las bases', () => {
  log(1_000_000, 1_0.0_1, 1e1_0, 0xFF_FF, 0b1010_0101, 0o7_7, .1_2, 1_2n);
});
prueba('sitios donde no puede ir', () => {
  for (const s of ['1__0', '1_', '1_.5', '1._5', '1_e5', '1e_5', '1e5_', '0_1', '0x_1', '0x1_', '0b_1', '08_1', '01_0', '1_n', '0_n'])
    log(s, lanza(() => (0, eval)(s)));
});
prueba('_1 es un identificador', () => {
  const _1 = 'nombre';
  log(_1);
});
prueba('no valen al convertir cadenas', () => {
  log(Number('1_000'), parseInt('1_000'), parseFloat('1_0.5'), lanza(() => BigInt('1_0')));
});
