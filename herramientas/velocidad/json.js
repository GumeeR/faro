// JSON y desestructurar.
const d = Array.from({ length: 2000 }, (_, i) => ({ id: i, nombre: 'n' + i, notas: [i, i / 3, null], mas: { a: true, b: 'á' + i } })); let t = 0;
for (let r = 0; r < 25; r++) { const e = JSON.parse(JSON.stringify(d)); for (const { id, notas: [a, b], mas: { b: x } } of e) t += id + a + b + x.length; } fin(t.toFixed(3));
