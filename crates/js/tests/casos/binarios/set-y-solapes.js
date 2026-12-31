const t = f => { try { return f(); } catch (e) { return e.name + ': ' + e.message; } };
const base = () => { const b = new ArrayBuffer(16); new Uint8Array(b).forEach((_, i, a) => a[i] = i + 1); return b; };
const hex = b => new Uint8Array(b).toHex();
const kinds = [Uint8Array, Int8Array, Uint8ClampedArray, Uint16Array, Int16Array, Float16Array, Uint32Array, Float32Array];
// Un array sobre otro, en el mismo búfer, con todos los tipos y en las dos direcciones.
for (const A of kinds) for (const B of kinds) {
  const line = [];
  for (const [from, to] of [[0, 0], [0, 4], [4, 0], [8, 4], [4, 8]]) {
    const b = base();
    const n = 2;
    new B(b, to, n).set(new A(b, from, n));
    line.push(hex(b));
  }
  console.log(A.name, B.name, line.join(' '));
}
{ const b = base(); const u = new Uint8Array(b); u.set(u.subarray(0, 10), 3); console.log(hex(b)); u.set(u.subarray(3, 13)); console.log(hex(b)); u.set(u); console.log(hex(b)); }
{ const b = base(); new Uint32Array(b).set(new Uint8Array(b, 0, 4)); console.log(hex(b)); }
{ const b = base(); new Uint32Array(b).set(new Uint8Array(b, 12, 4)); console.log(hex(b)); }
{ const b = base(); new Uint8Array(b).set(new Uint32Array(b)); console.log(hex(b)); }
{ const b = base(); new Uint8Array(b, 4).set(new Uint16Array(b, 0, 6)); console.log(hex(b)); }
// Arrays y parecidos.
const u = new Uint8Array(6);
u.set([1, 2]); u.set([3, '4'], 2); u.set({ length: 1, 0: 5 }, 4); u.set('6', 5); console.log(u);
u.set([, 9]); console.log(u); u.set([undefined, null, true, 'x'], '2'); console.log(u); u.set([], 6); u.set([7], 5.9); console.log(u);
console.log(t(() => u.set([1, 2], 5)), t(() => u.set([], 7)), t(() => u.set([1], -0.5)), t(() => u.set([1], NaN)), t(() => u.set()), t(() => u.set(undefined)), u);
u.set([4, { valueOf() { u[5] = 99; return 8; } }, 6]); console.log(u);
console.log(t(() => u.set([1, { valueOf() { throw new Error('a medias'); } }, 3])), u);
{ const a = [1, { valueOf() { a.length = 0; return 2; } }, 3]; u.fill(9).set(a); console.log(u); }
{ const a = [1, { valueOf() { a[2] = 77; return 2; } }, 3]; u.fill(9).set(a); console.log(u); }
{ const f = new Float32Array(3); f.set([1.1, , 3]); console.log(f); }
Array.prototype[1] = 42; { const f = new Float32Array(3); f.set([1, , 3]); console.log(f, new Uint8Array([1, , 3])); } delete Array.prototype[1];
// slice con una especie que mira en el mismo búfer.
{ const b = base(); const a = new Uint8Array(b, 0, 8); a.constructor = { [Symbol.species]: function (n) { return new Uint8Array(b, 2, n); } }; a.slice(0, 6); console.log(hex(b)); }
{ const b = base(); const a = new Uint8Array(b, 4, 8); a.constructor = { [Symbol.species]: function (n) { return new Uint8Array(b, 2, n); } }; a.slice(0, 6); console.log(hex(b)); }
{ const b = base(); const a = new Uint8Array(b, 0, 8); a.constructor = { [Symbol.species]: function (n) { return new Uint16Array(b, 2, n); } }; a.slice(0, 5); console.log(hex(b)); }
