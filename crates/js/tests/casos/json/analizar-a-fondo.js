// JSON.parse: lo que acepta, lo que rechaza y cómo lo explica.
const show = text => {
  try { console.log(JSON.stringify(text), '→', JSON.parse(text)); } catch (e) {
    console.log(JSON.stringify(text), '→', e.name, e.message);
  }
};
for (const good of [
  '0', '-0', '1.5e3', '1E+2', '-1e-2', '123456789012345678901234567890', '1e400', '-1e400', '5e-324', '0.1', '""', '"\\u00e9\\n\\/"',
  '"\\ud83d\\ude00"', '"\\ud83d"', ' [ 1 , 2 ] ', '{"a":{"b":[]}}', '[[[[]]]]', 'true', ' null\n', '\t{}\r\n', '{"a":1,"a":2}',
  '{"__proto__":5}', '{"constructor":1,"toString":2}', '{"0":1,"b":2,"-1":3,"00":4,"1":5}', '"\u2028\u2029"', '"\x7f"',
]) show(good);
console.log(
  Object.keys(JSON.parse('{"b":1,"2":1,"a":1,"1":1}')),
  Object.is(JSON.parse('-0'), -0),
  JSON.parse('{"__proto__":{"x":1}}').x,
);
for (const bad of [
  '', ' ', '01', '1.', '.5', '+1', '1e', '1e+', '0x10', '-', '--1', '1_000', 'NaN', 'Infinity', 'undefined', "'a'", '"a', '"\\x41"', '"\\u12g4"',
  '"\\u12', '"\n"', '"\t"', '"\\', '[1,]', '[,1]', '[1 2]', '[', '[1', ']', '{', '{"a"', '{"a":', '{"a":1', '{"a":1,', '{"a":1,}', '{,}',
  '{a:1}', "{'a':1}", '{"a" 1}', '{"a":1 "b":2}', '{1:2}', 'tru', 'truee', 'nul', 'nulL', 'falsy', '1 2', '{}{}', '[] x', '/* */ 1', '1 // x', '\ufeff1',
  '\u00a01', '\v1', '"\u0000"', 'x', '"a" "b"', '[1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,x,21,22,23,24,25,26,27,28,29,30]',
  '{"clave larga": "valor largo", "otra": falso, "más cosas": "que no se leen porque ya ha fallado"}',
]) show(bad);
for (const value of [
  undefined, null, true, 5, {}, [], [1], [[2]], () => 1, new String('[3]'), { toString: () => '{"x":1}' },
]) {
  try { console.log(typeof value, JSON.parse(value)); } catch (e) { console.log(typeof value, e.name, e.message); }
}
for (const odd of [Symbol('s'), 1n, { toString() { throw new TypeError('no se deja'); } }]) {
  try { console.log(JSON.parse(odd)); } catch (e) { console.log(e.name, e.message); }
}

// Ida y vuelta.
const everything = {
  n: [0, -1.5, 1e100],
  s: 'ñ"\\\u0001',
  deep: Array.from({ length: 50 }, (_, i) => ({ i, sub: [i, String(i)] })),
  b: [true, false, null],
};
console.log(JSON.stringify(JSON.parse(JSON.stringify(everything))) === JSON.stringify(everything));
console.log(
  JSON.parse('['.repeat(500) + ']'.repeat(500)).flat(Infinity),
  JSON.parse(`{"${'k'.repeat(1000)}":1}`)['k'.repeat(1000)],
);
