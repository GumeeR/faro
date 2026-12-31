const t = f => { try { return f(); } catch (e) { return e.name + ': ' + e.message; } };
const make = (K = Uint8Array, n = 8, max = 16) => { const b = new ArrayBuffer(n * K.BYTES_PER_ELEMENT, { maxByteLength: max * K.BYTES_PER_ELEMENT }); const a = new K(b); a.forEach((_, i) => a[i] = K.name[0] === 'B' ? BigInt(i + 1) : i + 1); return a; };
const evil = (action, value = 0) => ({ valueOf() { action(); return value; } });
{ // Longitudes que siguen al búfer.
  const b = new ArrayBuffer(8, { maxByteLength: 16 });
  const all = new Uint8Array(b), part = new Uint8Array(b, 2, 4), rest = new Uint16Array(b, 4), view = new DataView(b, 2), fixed = new DataView(b, 2, 4);
  for (const n of [8, 9, 16, 6, 5, 4, 3, 1, 0, 12]) {
    b.resize(n);
    console.log(n, [all, part, rest].map(a => [a.length, a.byteLength, a.byteOffset, a[0], 0 in a, Object.keys(a).length].join('/')).join(' '), t(() => view.byteLength), t(() => fixed.byteLength), t(() => view.byteOffset));
  }
  console.log(all, part, rest);
}
// Los argumentos encogen, separan o agrandan el búfer.
const actions = { encoge: a => a.buffer.resize(3 * a.BYTES_PER_ELEMENT), vacia: a => a.buffer.resize(0), separa: a => a.buffer.detached || a.buffer.transfer(), crece: a => a.buffer.resize(12 * a.BYTES_PER_ELEMENT) };
const uses = {
  fill1: (a, e) => a.fill(e(9)), fill2: (a, e) => a.fill(9, e(1)), fill3: (a, e) => a.fill(9, 0, e(6)),
  at: (a, e) => a.at(e(5)), indexOf: (a, e) => a.indexOf(6, e(0)), indexOf0: (a, e) => a.indexOf(undefined, e(0)), includes: (a, e) => a.includes(6, e(0)), includesU: (a, e) => a.includes(undefined, e(0)), lastIndexOf: (a, e) => a.lastIndexOf(2, e(7)),
  copy1: (a, e) => a.copyWithin(e(0), 1, 6), copy2: (a, e) => a.copyWithin(1, e(0), 6), copy3: (a, e) => a.copyWithin(5, 0, e(3)), copy4: (a, e) => a.copyWithin(0, 5, e(8)),
  slice1: (a, e) => a.slice(e(1)), slice2: (a, e) => a.slice(1, e(6)), slice0: (a, e) => a.slice(5, e(5)), subarray1: (a, e) => a.subarray(e(1)), subarray2: (a, e) => a.subarray(1, e(6)),
  with1: (a, e) => a.with(e(1), 5), with2: (a, e) => a.with(6, e(5)), with3: (a, e) => a.with(1, e(5)), join: (a, e) => a.join({ toString() { e(0).valueOf(); return '-'; } }),
  set: (a, e) => a.set([1, 2, e(3), 4, 5, 6]), set2: (a, e) => a.set([1, 2], e(1)), write: (a, e) => { a[6] = e(5); return a; }, write0: (a, e) => { a[0] = e(5); return a; },
  map: (a, e) => a.map((x, i) => i === 1 ? e(5) : x), forEach: (a, e) => { const l = []; a.forEach((x, i) => { l.push(x); if (i === 1) e().valueOf(); }); return l; },
  filter: (a, e) => a.filter((x, i) => (i === 1 && e().valueOf(), true)), every: (a, e) => { const l = []; a.every((x, i) => { l.push(x); if (i === 1) e().valueOf(); return true; }); return l; },
  find: (a, e) => a.find((x, i) => (i === 1 && e().valueOf(), x === undefined)), findLast: (a, e) => { const l = []; a.findLast((x, i) => { l.push(x); if (i === 6) e().valueOf(); }); return l; },
  reduce: (a, e) => a.reduce((s, x, i) => (i === 1 && e().valueOf(), s + '|' + x)), reduceRight: (a, e) => a.reduceRight((s, x, i) => (i === 6 && e().valueOf(), s + '|' + x)),
  iterate: (a, e) => { const l = []; for (const x of a) { l.push(x); if (l.length === 2) e().valueOf(); if (l.length > 20) break; } return l; }, spread: a => [...a],
  sort: (a, e) => a.sort((x, y) => (e().valueOf(), y - x)), toSorted: (a, e) => a.toSorted((x, y) => (e().valueOf(), y - x)), define: (a, e) => Object.defineProperty(a, 6, { value: e(5) }),
  reflect: (a, e) => Reflect.set(a, 6, e(5)), construct: (a, e) => new Uint8Array(a.buffer, 0, e(5)), construct2: (a, e) => new Uint8Array(a.buffer, e(4)), dataview: (a, e) => new DataView(a.buffer, e(4)).byteLength, dataview2: (a, e) => new DataView(a.buffer, 1, e(5)).byteLength,
  bufferSlice: (a, e) => a.buffer.slice(e(1), 7), bufferSlice2: (a, e) => a.buffer.slice(1, e(7)), resize: (a, e) => (a.buffer.resize(e(10)), a.buffer.byteLength), transfer: (a, e) => a.buffer.transfer(e(10)).byteLength,
  dvget: (a, e) => new DataView(a.buffer).getUint8(e(5)), dvset: (a, e) => new DataView(a.buffer).setUint8(5, e(1)), store: (a, e) => Atomics.store(a, 6, e(1)), add: (a, e) => Atomics.add(a, 1, e(1)), load: (a, e) => Atomics.load(a, e(6)), cas: (a, e) => Atomics.compareExchange(a, 1, 2, e(9)),
};
for (const [name, use] of Object.entries(uses)) for (const [what, action] of Object.entries(actions)) {
  const a = make();
  let done = false;
  const r = t(() => use(a, v => evil(() => { if (!done) { done = true; action(a); } }, v)));
  console.log(name, what, r, a);
}
for (const K of [Float32Array, BigInt64Array]) for (const name of ['with3', 'map', 'filter', 'copy2', 'slice1', 'reduce']) {
  const a = make(K); let done = false;
  const value = K === BigInt64Array && (name === 'with3' || name === 'map') ? 5n : 1;
  console.log(K.name, name, t(() => uses[name](a, () => evil(() => { if (!done) { done = true; actions.encoge(a); } }, value))));
}
// Una vista de longitud fija que se sale: no queda separada, pero tampoco se puede usar.
for (const name of ['fill1', 'fill2', 'copy1', 'slice1', 'subarray1', 'at', 'indexOf', 'includesU', 'join', 'with3', 'set', 'map', 'forEach', 'iterate', 'sort', 'store', 'reduce']) {
  const b = new ArrayBuffer(8, { maxByteLength: 16 }); let done = false;
  const a = new Uint8Array(b, 0, 8); a.forEach((_, i) => a[i] = i + 1);
  const r = t(() => uses[name](a, v => evil(() => { if (!done) { done = true; b.resize(3); } }, v)));
  console.log(name, r, a, t(() => a.keys()), t(() => a.reduce(() => 1)), t(() => a.fill(1)), a.byteOffset);
  b.resize(8); console.log(a);
}
