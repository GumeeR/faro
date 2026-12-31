// Un hueco deja ver lo que haya en el prototipo.
Array.prototype[1] = 'proto';
const a = [1, , 3];
console.log(
  a[1], 1 in a, a.hasOwnProperty(1), a.indexOf('proto'), a.join(), a.map(x => x), a.slice(), [...a],
  a.includes('proto'), a.concat([9]).hasOwnProperty(1), a.reduce((x, y) => x + '' + y),
);
const b = [, ,];
b.sort();
console.log(b.hasOwnProperty(0), b[0], b.length);
const c = [1, , 3];
console.log(c.reverse(), c.hasOwnProperty(1), c.shift(), c, c.hasOwnProperty(0));
delete Array.prototype[1];
console.log(a[1], a.indexOf('proto'), [1, , 3].join());
Object.defineProperty(Array.prototype, 2, {
  set(v) { said += 'set ' + v + ';'; },
  get() { return 'get'; },
  configurable: true,
});
let said = '';
const d = [0, 1];
d[2] = 'x';
const s1 = d.length + ',' + d.hasOwnProperty(2) + ',' + d[2];
d.push('y');
const s2 = d.length + ',' + d.hasOwnProperty(2);
const e = [0, 1, 2];
const s3 = [0, 1].concat(e.hasOwnProperty(2)).length + ',' + e.hasOwnProperty(2) + ',' + Array.from([7, 8, 9]).hasOwnProperty(2) + ',' + [1, 2, 3].map(x => x).hasOwnProperty(2) + ',' + [1, 2, , 4].join();
delete Array.prototype[2];
console.log(s1, s2, s3, said);
const g = new Array(5);
g[3] = 'q';
console.log(g, Object.keys(g), g.flat(), 0 in g);
for (const i in g) console.log(i);
for (const x of g) console.log(x);
delete g[3];
console.log(g, g.length);
var h = [, 'a', , 'b', ,];
console.log(h.length, h, JSON.stringify(h), h.findIndex(x => x === undefined), h.filter(() => true), Object.entries(h));
