// Ordenar con una función.
let x = 12345; const azar = () => (x = (x * 1103515245 + 12345) & 0x7fffffff); let t = 0;
for (let r = 0; r < 12; r++) { const a = Array.from({ length: 20_000 }, () => ({ k: azar(), v: r })); a.sort((p, q) => p.k - q.k); t = (t + a[777].k) % 99991; } fin(t);
