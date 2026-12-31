// Arrays corrientes: la criba de Eratóstenes.
function criba(n) { const a = []; for (let i = 0; i <= n; i++) a.push(true); for (let i = 2; i * i <= n; i++) if (a[i]) for (let j = i * i; j <= n; j += i) a[j] = false; let c = 0; for (let i = 2; i <= n; i++) if (a[i]) c++; return c; }
let t = 0; for (let r = 0; r < 6; r++) t += criba(400_000); fin(t);
