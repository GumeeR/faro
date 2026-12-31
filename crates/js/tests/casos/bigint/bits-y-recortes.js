// Los operadores de bits con BigInt negativos y los recortes a un número de bits, comprobados con aritmética.
const values = [0n, 1n, -1n, 2n, -2n, 255n, -255n, 256n, -256n, 2n ** 31n, -(2n ** 31n), 2n ** 32n - 1n, 2n ** 63n, -(2n ** 63n), 2n ** 64n, -(2n ** 64n) - 1n, 2n ** 64n - 1n,
  0x123456789abcdef0123456789abcdefn, -0x123456789abcdef0123456789abcdefn, 2n ** 128n, -(2n ** 128n), 10n ** 40n, -(10n ** 40n) + 7n];
let checks = 0, wrong = 0;
const same = (a, b, what) => { checks++; if (a !== b) { wrong++; console.log('mal', what, a, b); } };
const floorDiv = (a, b) => { const q = a / b; return a % b !== 0n && a < 0n !== b < 0n ? q - 1n : q; };
for (const a of values) {
  same(~a, -a - 1n, `~${a}`);
  for (const shift of [0n, 1n, 7n, 31n, 32n, 63n, 64n, 65n, 127n, 200n]) {
    same(a << shift, a * 2n ** shift, `${a} << ${shift}`);
    same(a >> shift, floorDiv(a, 2n ** shift), `${a} >> ${shift}`);
    same(a << -shift, a >> shift, `${a} << -${shift}`);
    same(a >> -shift, a << shift, `${a} >> -${shift}`);
  }
  for (const b of values) {
    same(a & b, ~(~a | ~b), `${a} & ${b}`);
    same(a ^ b, (a | b) - (a & b), `${a} ^ ${b}`);
    same((a & b) + (a | b), a + b, `${a} + ${b}`);
  }
  for (const bits of [0, 1, 8, 31, 32, 33, 63, 64, 65, 128, 200]) {
    const size = 2n ** BigInt(bits), unsigned = ((a % size) + size) % size;
    same(BigInt.asUintN(bits, a), unsigned, `asUintN(${bits}, ${a})`);
    same(
      BigInt.asIntN(bits, a),
      bits > 0 && unsigned >= size / 2n ? unsigned - size : unsigned,
      `asIntN(${bits}, ${a})`,
    );
  }
}
console.log(checks, wrong);
for (const a of values.slice(0, 12)) console.log(
  a, a & 0xf0n, a | 0xf0n, a ^ 0xf0n, a >> 3n, BigInt.asIntN(8, a), BigInt.asUintN(8, a),
);
const attempt = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, e.name + ':', e.message); }
};
attempt('>>>', () => 1n >>> 0n);
attempt('mezclar', () => 1n + 1);
attempt('mezclar bits', () => 1n & 1);
attempt('desplazar demasiado', () => 1n << 2n ** 64n);
attempt('desplazar demasiado a la derecha', () => [5n >> 2n ** 64n, -5n >> 2n ** 64n]);
attempt('cero desplazado', () => 0n << 2n ** 64n);
attempt('asIntN negativo', () => BigInt.asIntN(-1, 1n));
attempt('asIntN grande', () => BigInt.asIntN(2 ** 53, 1n));
attempt('asIntN con todos los bits', () => [BigInt.asIntN(2 ** 53 - 1, -5n), BigInt.asUintN(2 ** 20, 5n)]);
attempt('asUintN enorme con negativo', () => BigInt.asUintN(2 ** 53 - 1, -1n));
attempt('asIntN convierte', () => [BigInt.asIntN('8', '255'), BigInt.asIntN(8.9, true), BigInt.asUintN(NaN, 5n)]);
attempt('asIntN con un número', () => BigInt.asIntN(8, 5));
attempt('unario +', () => +1n);
let big = 1n;
console.log(big++, big, ++big, big--, -big, -(-big), typeof (big ** 100n), big ** 0n, (-2n) ** 63n, 0n ** 0n);
