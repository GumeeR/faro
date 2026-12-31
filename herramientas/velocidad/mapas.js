// Map y Set.
const m = new Map(), s = new Set(); let t = 0; for (let r = 0; r < 8; r++) { for (let i = 0; i < 60_000; i++) { m.set('k' + (i % 9000), i); s.add(i * 7 % 50_021); } for (const [k, v] of m) t = (t + v + k.length) % 1000003; } fin(t + s.size);
