// Enteros: sumar, comparar y operar con bits.
let s = 0; for (let i = 0; i < 60_000_000 / 4; i++) { s = (s + (i ^ (i >> 3))) | 0; if (s & 1) s ^= 0x55; } fin(s);
