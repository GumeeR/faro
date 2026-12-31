console.log(
  '5'.padStart(3, '0'), 'abc'.padStart(2), 'abc'.padStart(6), '|', 'abc'.padEnd(6), '|', 'abc'.padStart(8, '12'),
  'abc'.padEnd(8, '12'), 'abc'.padStart(8, ''), 'abc'.padEnd(5, undefined), '|', 'x'.padStart(4, 'ñ日'),
  'a'.padStart(NaN), 'a'.padEnd(5, 12345678), 'a'.padStart('3', null),
);
console.log(
  'ab'.repeat(3), 'ab'.repeat(0), 'ab'.repeat(2.9), 'ab'.repeat('2'), ''.repeat(1e9), 'ab'.repeat(), '-'.repeat(20),
);
for (const n of [-1, Infinity, -Infinity, 2 ** 30, NaN]) try {
  console.log(n, 'ab'.repeat(n).length);
} catch (e) { console.log(n, e.name, e.message); }
try { ''.padEnd(2 ** 30); } catch (e) { console.log(e.name, e.message); }
try {
  let s = 'x'.repeat(2 ** 28);
  s += s;
  console.log(s.length);
  s += s;
} catch (e) { console.log(e.name, e.message); }
