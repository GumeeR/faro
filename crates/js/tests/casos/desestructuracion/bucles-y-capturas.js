// Desestructurar en las cabeceras de los bucles, con variables capturadas.
const people = [
  { name: 'Ana', tags: ['x', 'y'], at: { city: 'Lugo' } },
  { name: 'Eva', tags: [], at: {} },
  { tags: ['z'], at: { city: 'Vigo', zip: 5 } },
];
const getters = [];
for (const { name = 'nadie', tags: [first = '-', ...others], at: { city = '?', ...more } } of people) {
  getters.push(() => [name, first, others, city, more]);
}
for (const get of getters) console.log(get());
for (const [i, { name }] of people.entries()) console.log(i, name);
for (const [key, { length }] of Object.entries({ uno: 'a', dos: [1, 2] })) console.log(key, length);
for (const [a, b = a] in { xy: 1, z: 2 }) console.log(a, b);
for (const { length, 0: head, [length - 1]: tail } in { primero: 1 }) console.log(length, head, tail);
for (let [i, j] = [0, 10]; i < j; [i, j] = [i + 3, j - 2]) getters.push(() => [i, j]);
console.log(getters.slice(3).map(get => get()));
var [v1, { v2 }] = [1, { v2: 2 }];
for (var { v3 } of [{ v3: 3 }, { v3: 4 }]);
console.log(v1, v2, v3);
const object = {}, array = [];
for (object.key of [1, 2]) array.push(object.key);
for ({ x: object.x, y: [array[array.length]] } of [{ x: 1, y: ['a'] }, { x: 2, y: ['b'] }]);
for (object['in'] in { p: 1, q: 2 }) array.push(object.in);
console.log(object, array);

// En un catch, con funciones que lo capturan.
const caught = [];
for (const error of [{ code: 1, info: { a: 'x' } }, { code: 2, info: { a: 'y' } }]) {
  try { throw error; } catch ({ code, info: { a, b = a + code } }) { caught.push(() => a + b + code); code = 0; }
}
console.log(caught.map(f => f()));

// Recorrer mapas modificando lo que se desestructura.
const stock = new Map([['pan', { n: 2, price: 1.5 }], ['sal', { n: 0, price: 0.5 }]]);
let total = 0;
for (let [name, { n, price }] of stock) { n++; name += '!'; total += n * price; }
console.log(total, [...stock.keys()]);
function sum({ left = null, right = null, value = 0 } = {}) {
  return value + (left && sum(left)) + (right && sum(right));
}
console.log(sum({ value: 1, left: { value: 2, right: { value: 3 } }, right: { value: 4 } }), sum());
const compose = ([f, ...rest]) => (f ? x => compose(rest)(f(x)) : x => x);
console.log(compose([x => x + 1, x => x * 2, String])(4));
