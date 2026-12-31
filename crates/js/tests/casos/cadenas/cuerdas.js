// La concatenación perezosa no se nota: ni al leer, ni al cortar, ni al comparar.
let s = '';
for (let i = 0; i < 20000; i++) s += i % 10;
console.log(s.length, s[12345], s.slice(-5), s.indexOf('90'), s === '0123456789'.repeat(2000));
let t = '';
for (let i = 0; i < 20000; i++) t = (i % 10) + t;
console.log(t.length, t[1], t.slice(0, 12));
let u = 'ñ';
for (let i = 0; i < 1000; i++) u = u + '日' + u.slice(0, 1);
console.log(u.length, u.codePointAt(999), u.lastIndexOf('日ñ'));
const parts = [];
for (let i = 0; i < 100; i++) parts.push('x'.repeat(i));
let joined = parts.reduce((a, b) => a + b);
console.log(joined.length, joined === 'x'.repeat(4950));
const map = {};
map['ab'.repeat(20) + 'c'] = 1;
console.log(map['ab'.repeat(20).concat('c')], ('a' + 'b'.repeat(40)) in { ['a' + 'b'.repeat(40)]: 1 });
let deep = 'a';
for (let i = 0; i < 200000; i++) deep = (i % 2 ? deep + 'b' : 'c' + deep);
console.log(deep.length, deep[0], deep[deep.length - 1], deep.indexOf('a'));
const big = 'abcdefghij'.repeat(1000);
const cut = big.slice(5, 9000);
console.log(
  cut.length,
  cut.slice(0, 7),
  cut.slice(100, 110),
  (cut + 'Z').slice(-3),
  cut.replace('fghij', '#').slice(0, 5),
);
