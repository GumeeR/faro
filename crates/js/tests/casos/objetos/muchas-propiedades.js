// Objetos con miles de propiedades, borrados a mitad y claves que parecen números: el orden de la norma se mantiene.
const big = {};
for (let i = 0; i < 3000; i++) big['k' + (i * 7919) % 3000] = i;
const keys = Object.keys(big);
console.log(keys.length, keys.slice(0, 4), keys.at(-1), big.k5, 'k2999' in big, big.nada);
for (let i = 0; i < 3000; i += 3) delete big['k' + i];
console.log(Object.keys(big).length, 'k3' in big, big.k4, Object.keys(big)[1]);
for (let i = 0; i < 9; i += 3) big['k' + i] = 'vuelve';
console.log(Object.keys(big).slice(-3), Object.values(big).slice(-3), Object.entries(big).length);
Object.defineProperty(big, 'k1', { enumerable: false });
Object.defineProperty(big, 'k2', { get: () => 'calculada', configurable: true });
console.log(
  Object.keys(big).includes('k1'),
  big.k2,
  Object.getOwnPropertyDescriptor(big, 'k2').set,
  Object.getOwnPropertyNames(big).length,
);
Object.freeze(big);
big.k4 = 'no';
big.nueva = 1;
delete big.k4;
console.log(typeof big.k4, 'nueva' in big, Object.isFrozen(big), Object.isExtensible(big));

const mixed = {};
for (const key of [
  'b', '10', 'a', '9', '-1', '01', '1.5', ' 1', '4294967294', '4294967295', '4294967296', '9007199254740991', '1e3',
  '0', '', 'Infinity', 'NaN', '-0',
]) mixed[key] = key.length;
console.log(Object.keys(mixed));
delete mixed[9];
mixed['9'] = 'otra vez';
mixed.a = 'cambiada';
console.log(Object.keys(mixed).slice(0, 5), JSON.stringify(mixed));
for (const key in mixed) if (key === '10') {
  delete mixed.b;
  mixed.tarde = 1;
} else if (key === 'b' || key === 'tarde') console.log('visitada', key);

// Índices sueltos en objetos corrientes.
const sparse = {};
for (let i = 0; i < 100; i++) sparse[(i * 37) % 1000 * 1000] = i;
console.log(Object.keys(sparse).slice(0, 3), Object.keys(sparse).length, sparse[37000], sparse['037000']);
for (const key of Object.keys(sparse)) if (+key > 5000) delete sparse[key];
console.log(sparse);
const counted = {};
for (const word of 'el perro y el gato y el ratón constructor toString __proto__ valueOf el'.split(
  ' ',
)) counted[word] = (Object.hasOwn(counted, word) ? counted[word] : 0) + 1;
console.log(counted, Object.keys(counted).length);
const clean = Object.create(null);
for (const word of ['constructor', '__proto__', 'x', 'constructor', '__proto__']) clean[word] = (clean[word] ?? 0) + 1;
console.log(clean, '__proto__' in clean, Object.getPrototypeOf(clean));

// Copiar y comparar.
const copy = { ...mixed }, assigned = Object.assign({}, mixed), again = Object.fromEntries(Object.entries(mixed));
console.log([copy, assigned, again].map(o => JSON.stringify(o) === JSON.stringify(mixed)));
const wide = Object.fromEntries(Array.from({ length: 200 }, (_, i) => ['f' + i, i]));
const { f0, f199, ...others } = wide;
console.log(f0, f199, Object.keys(others).length, Object.values(others).reduce((a, b) => a + b));
let depth = {};
for (let i = 0; i < 2000; i++) depth = Object.create(depth, i % 500 ? {} : {
  ['p' + i]: { value: i, enumerable: true },
});
let found = 0;
for (const key in depth) found += depth[key];
console.log(found, depth.p500, depth.p1, 'p1500' in depth);
