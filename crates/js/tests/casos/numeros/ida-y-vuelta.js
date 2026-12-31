// Muchos números al azar convertidos a texto de todas las maneras. Se compara un resumen: si algo cambia, dice en qué grupo.
let seed = 20240607;
const random = () => (seed = (Math.imul(seed, 1103515245) + 12345) >>> 0);
const floats = [];
for (let i = 0; i < 400; i++) {
  const mantissa = 1 + random() / 2 ** 32 + random() / 2 ** 64;
  floats.push((random() & 1 ? -1 : 1) * mantissa * 2 ** ((random() % 2100) - 1074));
}
for (let i = 0; i < 200; i++) floats.push(
  (random() % 2000000) / 10 ** (random() % 9),
  random() / 7,
  random() * random(),
  -random() / 1e15,
);
floats.push(
  0, -0, 5e-324, 2.2250738585072014e-308, 1.7976931348623157e308, 2 ** 53, 2 ** 53 + 2, 1e21, 1e-6, 1e-7,
  123456789.123456789, 0.1 + 0.2,
);
let hash = 0;
const mix = text => { for (let i = 0; i < text.length; i++) hash = (Math.imul(hash, 31) + text.charCodeAt(i)) | 0; };
const group = (name, f) => {
  hash = 0;
  let bad = 0;
  for (const x of floats) { let text; try { text = f(x); } catch (e) { text = e.name; bad++; } mix(String(text)); }
  console.log(name, hash, bad);
};
group('String', String);
group('ida y vuelta', x => Object.is(Number(String(x)), x === 0 ? 0 : x));
for (const digits of [0, 1, 2, 10, 20, 50, 100]) group(`toFixed(${digits})`, x => x.toFixed(digits));
for (const digits of [
  undefined, 0, 1, 5, 16, 17, 21, 100,
]) group(`toExponential(${digits})`, x => x.toExponential(digits));
for (const digits of [undefined, 1, 2, 7, 17, 21, 100]) group(`toPrecision(${digits})`, x => x.toPrecision(digits));
for (const radix of [2, 3, 7, 8, 16, 29, 36]) group(`toString(${radix})`, x => x.toString(radix));
group('parseFloat', x => parseFloat(x.toExponential(25) + 'px'));
group('parseInt', x => parseInt(x.toString(16), 16));
group('Number de texto largo', x => Number(x.toPrecision(60)));
group('enteros de 32 bits', x => [x | 0, x >>> 0, ~x, x << 3, x >> 1, x >>> 5].join());
group('fround', x => Math.fround(x));
group('clz32', x => Math.clz32(x));
group('trunc y redondeos', x => [Math.trunc(x), Math.round(x), Math.floor(x), Math.ceil(x), Math.sign(x)].join());
group('restos', x => [x % 7, x % 0.1, x % -3, 1e10 % x].join());
group('BigInt', x => BigInt(Math.trunc(x)));
group('JSON', x => JSON.stringify([x, -x]));
group('cadena de operaciones', x => ((x * 3 - 1) / 7 + 0.5) ** 2);
// Y al revés: textos con muchas cifras.
hash = 0;
for (let i = 0; i < 500; i++) {
  let text = String(random()) + String(random()) + '.' + String(random()) + 'e' + ((random() % 640) - 330);
  mix(String(Number(text)));
  mix(String(Number('.' + text.replaceAll('.', ''))));
}
console.log('desde texto', hash);
for (const hard of ['9007199254740993', '9007199254740992.5', '1.7976931348623158e308', '1.7976931348623159e308', '2.4703282292062327e-324', '2.4703282292062328e-324',
  '0.500000000000000166533453693773481063544750213623046875', '3.518437208883201171875e13', '62.5364939768271845828', '8.10109172351e-10', '1.50000000000000011102230246251565', '89255e-22',
  '104110013277974872254e-225', '2.22507385850720113605740979670913197593481954635164564e-308', '1' + '0'.repeat(400) + 'e-400', '0.' + '0'.repeat(400) + '1e401', '179769313486231580793' + '0'.repeat(289)]) console.log(hard.slice(0, 40), Number(hard));
