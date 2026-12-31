const a = [1, 2, 3, 4, 5];
a.length = 2;
console.log(a, a.length);
a.length = 5;
console.log(a, 3 in a);
a[10] = 'x';
console.log(a.length, a);
a.length = 0;
console.log(a, a[0]);
a[2 ** 32 - 2] = 'fin';
console.log(a.length, Object.keys(a));
a[2 ** 32 - 1] = 'fuera';
console.log(a.length, Object.keys(a));
try { a.push('más'); } catch (e) { console.log(e.name, e.message, a.length, a[4294967295], a[4294967296]); }
const b = [];
b['3'] = 1;
b['03'] = 2;
b[3.5] = 3;
b[-1] = 4;
b['4294967295'] = 5;
console.log(b.length, b);
for (const v of [-1, 1.5, 'x', 2 ** 32, null, '3', true, {}]) try {
  const c = [1, 2];
  c.length = v;
  console.log(v, c.length);
} catch (e) { console.log(v, e.name, e.message); }
const f = Object.freeze([1, 2]);
for (const g of [
  () => { 'use strict'; f.length = 0; },
  () => { 'use strict'; f.push(1); },
  () => { 'use strict'; f[0] = 5; },
  () => { 'use strict'; f[2] = 5; },
  () => f.pop(),
  () => f.sort(),
  () => f.reverse(),
  () => f.shift(),
  () => f.unshift(0),
  () => f.splice(0, 1),
  () => f.fill(0),
  () => f.copyWithin(0, 1),
]) try { g(); console.log('ok'); } catch (e) { console.log(e.name, e.message); }
console.log(f);
const d = [1, 2, 3];
Object.defineProperty(d, 'length', { writable: false });
for (const g of [
  () => { 'use strict'; d.length = 1; },
  () => { 'use strict'; d[3] = 1; },
  () => d.push(9),
  () => d.pop(),
  () => { d[0] = 'z'; },
  () => Object.defineProperty(d, 'length', { value: 3 }),
  () => Object.defineProperty(d, 'length', { value: 2 }),
]) try { g(); console.log('ok'); } catch (e) { console.log(e.name, e.message); }
console.log(d, Object.getOwnPropertyDescriptor(d, 'length'));
const e = [1, 2, 3, 4];
Object.defineProperty(e, 1, { configurable: false });
e.length = 0;
console.log(e.length, e);
try { (() => { 'use strict'; e.length = 0; })(); } catch (x) { console.log(x.name, x.message); }
let calls = 0;
const z = [1, 2, 3];
z.length = { valueOf() { calls++; return 1; } };
console.log(z.length, calls);
