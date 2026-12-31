// Crear y soltar objetos: árboles binarios.
const arbol = (n) => (n === 0 ? { i: null, d: null } : { i: arbol(n - 1), d: arbol(n - 1) }), cuenta = (a) => (a.i === null ? 1 : 1 + cuenta(a.i) + cuenta(a.d));
let t = 0; for (let r = 0; r < 24; r++) t += cuenta(arbol(14)); fin(t);
