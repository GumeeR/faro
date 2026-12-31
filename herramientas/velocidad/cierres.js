// Funciones que se pasan a otras.
const suma = (k) => (x) => x + k; let a = Array.from({ length: 1000 }, (_, i) => i), t = 0;
for (let r = 0; r < 700; r++) { a = a.map(suma(r & 1)).map((x) => x % 5000); t += a.filter((x) => x & 1).reduce((p, x) => p + x, 0); } fin(t);
