// Un for-in mientras cambian el objeto y sus prototipos.
const e = { a: 1, b: 2 };
for (const k in e) { Object.setPrototypeOf(e, { heredada: 1 }); console.log(k); }
const p2 = { x: 1, y: 2, z: 3 };
const e2 = Object.create(p2, { a: { value: 1, enumerable: true, configurable: true } });
for (const k in e2) { console.log(k); delete p2.y; p2.w = 4; }
const e3 = Object.create(p2, { a: { value: 1, enumerable: true, configurable: true } });
for (const k in e3) { console.log(k); if (k === 'a') { Object.setPrototypeOf(e3, { x: 5, q: 6 }); } }
const px = new Proxy({ a: 1, b: 2 }, {
  ownKeys() { console.log('ownKeys'); return ['b', 'a', 'c']; },
  getOwnPropertyDescriptor(t, k) { console.log('gopd', k); return Reflect.getOwnPropertyDescriptor(t, k); },
  getPrototypeOf() { console.log('proto'); return { r: 1, a: 5 }; },
  has(t, k) { console.log('has', k); return k in t; },
});
for (const k in px) console.log(k);
const arr = [1, 2, 3];
for (const k in arr) { console.log(k); arr.push(1); arr.length = 2; }
const o5 = { a: 1, b: 2, c: 3 };
for (const k in o5) { console.log(k); Object.defineProperty(o5, 'b', { enumerable: false }); }
const o6 = { a: 1, b: 2, c: 3 };
for (const k in o6) { console.log(k); delete o6.c; o6.c = 1; delete o6.b; }
