// Un intérprete dentro del intérprete: un `switch` grande, como en el código de verdad.
const P = [[0, 0, 0], [0, 1, 1], [0, 2, 2_000_000], [1, 0, 1], [2, 0, 7], [3, 1, 1], [4, 1, 3], [5, 0, 0]];
function corre(p) { const r = [0, 0, 0, 0]; let pc = 0; for (;;) { const [op, a, b] = p[pc++]; switch (op) { case 0: r[a] = b; break; case 1: r[a] += r[b]; break; case 2: r[a] %= 1000003 + b; break; case 3: r[a] += b; break; case 4: if (r[a] < r[2]) pc = b; break; case 5: return r[a]; } } } fin(corre(P));
