// La división larga: los casos que obligan a corregir el cociente estimado.
const B = 2n ** 32n, D = 2n ** 64n;
let bad = 0, count = 0;
let s = 88172645463325252n;
const next = () => { s ^= (s << 13n) & (D - 1n); s ^= s >> 7n; s ^= (s << 17n) & (D - 1n); return s; };
const pieces = [0n, 1n, 2n, B - 1n, B, B + 1n, B / 2n, B / 2n - 1n, D - 1n, D / 2n];
const make = n => {
  let r = 0n;
  for (let i = 0; i < n; i++) r = r * B + (Number(next() % 3n) === 0 ? pieces[Number(next() % 10n)] % B : next() % B);
  return r;
};
for (let i = 0; i < 1500; i++) {
  const a = make(1 + i % 9), b = make(1 + i % 5) || 1n;
  const q = a / b, r = a % b;
  count++;
  if (q * b + r !== a || r >= b || r < 0n) bad++;
  const n = -a / b, m = -a % b;
  if (n * b + m !== -a || m > 0n) bad++;
  if (BigInt(a.toString()) !== a || BigInt('0x' + a.toString(16)) !== a) bad++;
  if ((a << 37n) >> 37n !== a || (a * b) / b !== a) bad++;
}
console.log(count, bad);
console.log(
  (D * D - 1n) / (D - 1n), (D * D * D) / (D * D - 1n), (B ** 5n - 1n) / (B ** 3n - 1n), (B ** 5n) % (B ** 3n + 1n),
);
const big = 7n ** 700n, small = 3n ** 401n;
console.log(
  (big / small).toString().slice(0, 40),
  (big % small).toString().slice(0, 40),
  (big * small).toString().length,
  (big ** 3n).toString(36).length,
);
