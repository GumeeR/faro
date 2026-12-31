// Map y Set mientras alguien los modifica: lo que se añade se visita y lo que se borra no.
const map = new Map([['a', 1], ['b', 2], ['c', 3]]);
const visited = [];
for (const [key, value] of map) {
  visited.push(key + value);
  if (key === 'a' && value === 1) { map.delete('b'); map.set('d', 4); }
  if (key === 'd') { map.delete('a'); map.set('a', 5); map.delete('d'); }
}
console.log(visited, [...map]);

const set = new Set([1, 2, 3]);
set.forEach(x => { visited.push(x); if (x < 6) set.add(x + 3); if (x === 2) set.delete(3); });
console.log(visited.slice(5), [...set]);

const cleared = new Set([1, 2, 3]);
const seen = [];
for (const x of cleared) { seen.push(x); if (x === 2 && seen.length === 2) { cleared.clear(); cleared.add(9).add(2); } }
console.log(seen, [...cleared]);

// Un iterador que ya ha terminado no vuelve a empezar.
const it = cleared.values();
console.log([...it], cleared.add('nuevo').size, it.next());
const pending = map.keys();
map.clear();
console.log(pending.next(), map.set('z', 1).size, pending.next());

// Muchos borrados: la tabla se compacta y los iteradores tienen que enterarse.
const big = new Map(Array.from({ length: 1000 }, (_, i) => [i, i]));
let count = 0, sum = 0;
for (const [key] of big) {
  count++;
  sum += key;
  for (let i = 1; i < 10; i++) big.delete(key + i);
  if (key === 500) for (let i = 0; i < 100; i++) big.set('extra' + i, i);
  if (count > 2000) break;
}
console.log(count, sum, big.size);
const churn = new Set();
for (let i = 0; i < 5000; i++) { churn.add(i); if (i >= 10) churn.delete(i - 10); }
console.log([...churn].join());

// Varios iteradores a la vez.
const shared = new Set(['x', 'y', 'z']), one = shared.values(), two = shared.values();
one.next();
shared.delete('x');
shared.delete('y');
console.log(one.next().value, two.next().value, one.next().done, two.next().done);
shared.add('w');
console.log(one.next(), two.next());
