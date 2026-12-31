// `+` suma o une según lo que den sus operandos al convertirse en primitivos.
const values = [
  1, -0, NaN, '', 'a', '5', true, null, undefined, [], [1, 2], {}, 7n, () => 1, new Number(3), new String('s'),
  Object(2n),
];
for (const a of values) {
  const row = [];
  for (const b of values) {
    try {
      const r = a + b;
      row.push(typeof r === 'string' ? JSON.stringify(r) : Object.is(r, -0) ? '-0' : String(r));
    } catch (e) { row.push(e.constructor.name); }
  }
  console.log(row.join(' | '));
}
const log = [];
const tracer = (name, value) => ({
  valueOf() { log.push(name + '.valueOf'); return value; },
  toString() { log.push(name + '.toString'); return name; },
});
console.log(tracer('a', 1) + tracer('b', 2), log.splice(0));
console.log(`${tracer('c', 1)}`, log.splice(0));
console.log(tracer('d', {}) + '', log.splice(0));
console.log('' + { [Symbol.toPrimitive]: hint => hint }, +{
  [Symbol.toPrimitive]: hint => hint.length,
}, `${{ [Symbol.toPrimitive]: hint => hint }}`);
