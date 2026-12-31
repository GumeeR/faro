// Números de decenas de miles de cifras: según el tamaño se multiplican y dividen de otra manera, y el resultado es el mismo.
const digest = (n, radix = 16) => {
  const text = n.toString(radix);
  let hash = 0;
  for (let i = 0; i < text.length; i++) hash = (hash * 31 + text.charCodeAt(i)) | 0;
  return `${text.length}:${hash}`;
};
const ones = bits => (1n << BigInt(bits)) - 1n;
for (const bits of [57_599, 57_600, 57_601, 65_536, 131_072, 200_000]) {
  const a = ones(bits), b = 3n ** BigInt(Math.floor(bits / 1.585));
  console.log(bits, digest(a * a), digest(a * b), digest(b * b), a * a === (a << BigInt(bits)) - a);
  console.log((a * b + 7n) / b === a, (a * b + 7n) % b, digest((a * a) / b), digest((a * a) % b), digest(-a * b));
}
const long = 7n ** 40_000n, short = 11n ** 900n;
console.log(digest(long * short), (long * short) / long === short, digest(long / short), digest(long % short));
for (const radix of [2, 3, 7, 8, 10, 16, 32, 36]) console.log(radix, digest(long, radix));
const text = long.toString();
console.log(text.length, text.slice(0, 20), text.slice(-20), BigInt(text) === long);
console.log(BigInt('0x' + long.toString(16)) === long, BigInt('0b' + long.toString(2)) === long, BigInt('0o' + long.toString(8)) === long);
console.log(BigInt('-' + text) === -long, BigInt('0'.repeat(5000) + text) === long, BigInt.asUintN(200, long), BigInt.asIntN(120_000, long) === long);
