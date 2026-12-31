// Cuándo dos claves son la misma: como Object.is, salvo que -0 y 0 son iguales.
const map = new Map();
const keys = [0, -0, NaN, 0 / 0, '0', 0n, -0n, 1n, 1, 1.0, true, 'true', null, undefined, 'null', '', Symbol.iterator, 2 ** 53, 2n ** 53n];
for (const key of keys) map.set(key, (map.get(key) ?? 0) + 1);
for (const [key, value] of map) console.log(typeof key, String(key), Object.is(key, -0), value);
console.log(map.size, map.has(-0), map.has(NaN), map.get(0n), map.get('1'));

// Textos iguales hechos de maneras distintas.
const parts = ['a', 'b', 'c'];
map.set('abc', 'encontrado');
console.log(map.get(parts.join('')), map.get('a' + parts[1] + 'c'), map.get('xabcx'.slice(1, 4)), map.get('ABC'.toLowerCase()));
map.set('ñandú', 1).set('日本語', 2).set('😀', 3).set('\ud83d', 4);
console.log(map.get('ñan' + 'dú'), map.get(['日本', '語'].join('')), map.get('\ud83d' + '\ude00'), map.get('😀'[0]));
const big = 2n ** 200n;
map.set(big, 'grande');
console.log(map.get(2n ** 100n * 2n ** 100n), map.get(big + 1n), map.get(-big));

// Los objetos, por identidad.
const a = {}, b = {};
const set = new Set([a, b, a, {}, [], []]);
console.log(set.size, set.has(a), set.has({}), set.delete(b), set.has(b), set.delete(b));

// Números enteros guardados de las dos maneras.
const numbers = new Set([1, 2, 3]);
console.log(numbers.has(0.5 + 0.5), numbers.has(6 / 2), numbers.has(Math.sqrt(4)), numbers.has(-(-1)), numbers.has(2.0000001));
console.log(new Set([1e21, 1e21 + 1, 2 ** 31, 2147483648, -(2 ** 31), 4294967295, 0.1 + 0.2, 0.3]).size);
console.log([...new Set([3, 1, 2, 1, 3])], [...new Set('mississippi')].join(''));
