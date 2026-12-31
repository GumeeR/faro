// JSON.rawJSON, JSON.isRawJSON y el tercer argumento de la función de JSON.parse.
const attempt = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, e.name + ':', e.message); }
};
const big = JSON.rawJSON('12345678901234567890');
console.log(JSON.stringify({ big, list: [big, JSON.rawJSON('"texto"'), JSON.rawJSON('null'), JSON.rawJSON('1.0')] }));
console.log(
  JSON.isRawJSON(big), JSON.isRawJSON({ rawJSON: '1' }), JSON.isRawJSON(5), JSON.isRawJSON(), JSON.isRawJSON(null),
);
console.log(Object.isFrozen(big), Object.getPrototypeOf(big), Object.keys(big), big.rawJSON, typeof big);
for (const text of [
  '1', '-0', '"a"', 'true', '1e3', '', ' 1', '1 ', '\n1', '{}', '[]', 'x', '01', '"a', undefined, 5, null, 1n,
]) {
  attempt(
    `rawJSON(${JSON.stringify(typeof text === 'bigint' ? String(text) : text)})`,
    () => JSON.rawJSON(text).rawJSON,
  );
}
attempt('rawJSON(símbolo)', () => JSON.rawJSON(Symbol()));
console.log(
  JSON.stringify({ a: 1n }, (key, value) => (typeof value === 'bigint' ? JSON.rawJSON(value.toString()) : value)),
);
console.log(JSON.stringify([big], null, 2), JSON.stringify(big), JSON.stringify({ x: { ...big } }));

// El texto original de los primitivos.
const sources = [];
const text = '{"a": 1.0, "b": [ -0, 1e3, "x\\u0041", true, null, {} , []], "c": {"d": 12345678901234567890}}';
JSON.parse(text, function (key, value, context) {
  sources.push([key, context.source, Object.keys(context).length]);
  return value;
});
console.log(sources);
console.log(
  JSON.parse(
    '{"n": 12345678901234567890}',
    (key, value, { source }) => (typeof value === 'number' ? BigInt(source) : value),
  ),
);
// Si el valor ya no es el que se leyó, no hay texto.
const changed = [];
JSON.parse('[1, 2, {"x": 3}]', function (key, value, context) {
  if (key === '0') { this[1] = 'otro'; this[2] = { x: 3, y: 4 }; }
  changed.push([key, typeof value, context.source]);
  return value;
});
console.log(changed);
console.log(
  JSON.parse('[1,2,3]', (key, value) => (key === '1' ? undefined : value)),
  JSON.parse('{"a":1,"b":2}', (k, v) => (k === 'a' ? undefined : v)),
);
attempt('la función falla', () => JSON.parse('[1]', () => { throw new Error('mío'); }));
