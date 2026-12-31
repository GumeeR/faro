// El tercer argumento de JSON.stringify, y la lista de claves del segundo.
const data = {
  a: 1,
  list: [1, [], {}, [2, { b: null }]],
  empty: {},
  none: [],
  text: 'x\ny',
  nested: { deep: { er: true } },
};
for (const gap of [
  0, 1, 2, 10, 11, -3, 2.9, NaN, '', '--', 'más de diez letras', '\t', null, true, {}, new Number(3), new String('*'),
  undefined,
]) {
  console.log(typeof gap, String(gap), JSON.stringify([1, { a: [2] }], null, gap));
}
console.log(JSON.stringify(data, null, 2));
console.log(JSON.stringify(data, null, '. '));
console.log(
  JSON.stringify([], null, 2), JSON.stringify({}, null, 2), JSON.stringify([[]], null, 2),
  JSON.stringify([{}], null, 2),
);
console.log(JSON.stringify({ a: undefined }, null, 2), JSON.stringify([undefined], null, 2));

// Solo las claves de la lista, y en su orden.
const order = { b: 1, a: 2, c: { a: 3, b: 4, d: 5 }, 1: 'uno', 0: 'cero' };
console.log(
  JSON.stringify(order, ['a', 'b']),
  JSON.stringify(order, ['c', 'd']),
  JSON.stringify(order, [0, 1, 'c', 'a']),
);
console.log(JSON.stringify(order, []), JSON.stringify(order, [
  'a', 'a', new String('b'), new Number(1), {}, null, true, Symbol(),
]));
console.log(
  JSON.stringify([order, order], ['a']),
  JSON.stringify(order, new Proxy(['b'], {})),
  JSON.stringify(order, { 0: 'a', length: 1 }),
);
console.log(JSON.stringify(order, ['c', 'a'], 1));

// La función recibe el objeto, la clave como texto y el valor ya pasado por toJSON.
const log = [];
const out = JSON.stringify({ x: [5, { toJSON: key => 'json de ' + key }], y: 2n && 1 }, function (key, value) {
  log.push([typeof key, key, Array.isArray(this) ? 'array' : typeof this, typeof value]);
  return key === 'y' ? undefined : value;
});
console.log(out, log);
console.log(JSON.stringify({ a: 1, b: [1, 2] }, (key, value) => typeof value === 'number' ? value * 2 : value));
let turns = 0;
console.log(JSON.stringify({ a: { b: 1 } }, (key, value) => (turns++ < 3 && key === '' ? { cambiado: value } : value)));
console.log(
  JSON.stringify('x', (key, value) => value + '!'),
  JSON.stringify(undefined, () => 5),
  JSON.stringify(null, () => undefined),
);
console.log(JSON.stringify([1, 2, 3], (key, value) => (key === '1' ? undefined : value)));
console.log(JSON.stringify([3], (key, value) => (typeof value === 'number' ? Symbol() : value)));
