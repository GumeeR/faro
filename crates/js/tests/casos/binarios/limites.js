const t = f => { try { const v = f(); return v?.byteLength ?? v; } catch (e) { return e.name + ': ' + e.message; } };
for (const n of [2 ** 53, 2 ** 53 - 1, 2 ** 50, 1e300, Infinity, -1, -Infinity]) {
  console.log(n, t(() => new ArrayBuffer(n)), t(() => new SharedArrayBuffer(n)), t(() => new ArrayBuffer(0, { maxByteLength: n })), t(() => new Uint8Array(n)), t(() => new Float64Array(n)), t(() => new Uint8Array(new ArrayBuffer(8), n)), t(() => new Uint8Array(new ArrayBuffer(8), 0, n)), t(() => new Uint32Array(new ArrayBuffer(8), 0, n)), t(() => new DataView(new ArrayBuffer(8), n)), t(() => new DataView(new ArrayBuffer(8), 0, n)));
}
console.log(t(() => new Uint8Array({ length: 2 ** 53 })), t(() => new Uint8Array({ length: Infinity })), t(() => Uint8Array.from({ length: 2 ** 52 })), t(() => new ArrayBuffer(1).transfer(2 ** 52)), t(() => new ArrayBuffer(1).transfer(2 ** 53)), t(() => new Uint8Array(1).set({ length: 2 ** 53 })));
console.log(t(() => new Uint8Array(1).subarray(2 ** 60).length), t(() => new Uint8Array(1).slice(-(2 ** 60)).length), t(() => new Uint8Array(1).fill(1, -Infinity, Infinity)[0]), new Uint8Array(1)[2 ** 32 - 1], new Uint8Array(1)[2 ** 53]);
let n = 0;
for (let i = 0; i < 400; i++) n += new Uint8Array(1 << 20).fill(1)[i];
console.log(n);
