// Decimales: el conjunto de Mandelbrot.
function puntos(n) { let dentro = 0; for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) { const a = x * 3 / n - 2, b = y * 2 / n - 1; let u = 0, v = 0, i = 0; while (i < 100 && u * u + v * v < 4) { const t = u * u - v * v + a; v = 2 * u * v + b; u = t; i++; } if (i === 100) dentro++; } return dentro; }
fin(puntos(260));
