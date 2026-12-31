const a = [1, 2];
a.x = 'x';
a['-1'] = 'neg';
a[Symbol('s')] = 1;
a[1.5] = 'uno y medio';
console.log(a, Object.keys(a), Reflect.ownKeys(a), Object.values(a), a.length);
for (const k in a) console.log(k, typeof k);
const b = Object.assign([], { 0: 'a', length: 3, y: 1 });
console.log(b, { ...[1, 2] }, { ...'ab' }, Object.assign({}, [1], 'zy'));
console.log(Object.getOwnPropertyDescriptors([1]));
console.log(
  [] + [],
  [] == false,
  +[],
  +[5],
  ![] + [],
  [2] * [3],
  [1, 2] == '1,2',
  [] instanceof Object,
  Array.prototype.length,
  Array.prototype,
  typeof Array.prototype,
  Object.prototype.toString.call([]),
);
const p = Object.create([1, 2, 3]);
console.log(p.length, p[1], Array.isArray(p));
p[0] = 'z';
p.push('n');
console.log(p.length, p, Object.keys(p));
const c = Object.setPrototypeOf([1, 2], null);
console.log(c.length, c[0], c.push);
c[5] = 1;
console.log(c.length);
console.log(
  Object.getOwnPropertyNames(Array.prototype).join(),
  Object.getOwnPropertyNames(Array).join(),
  Object.keys(Array.prototype[Symbol.unscopables]).join(),
);
console.log([
  'concat', 'copyWithin', 'fill', 'flat', 'includes', 'indexOf', 'push', 'slice', 'splice', 'unshift', 'with',
  'toSpliced', 'at',
].map(m => [][m].length).join());
