// Arrays con tipo: mezclar y resumir octetos.
const b = new Uint8Array(1 << 16), w = new Uint32Array(1 << 14); let h = 2166136261;
for (let r = 0; r < 40; r++) { for (let i = 0; i < b.length; i++) b[i] = (i * 31 + r) ^ (b[(i + 7) & 65535] >> 1); for (let i = 0; i < w.length; i++) { w[i] = (b[i * 4] | b[i * 4 + 1] << 8 | b[i * 4 + 2] << 16) >>> 0; h = Math.imul(h ^ w[i], 16777619); } } fin(h >>> 0);
