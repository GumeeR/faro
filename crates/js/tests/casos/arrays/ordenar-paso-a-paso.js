// Ordenar con comparadores que mienten: el resultado depende de qué se compara y en qué orden.
let state = 1;
const rnd = () => (state = (state * 48271) % 2147483647) / 2147483647;
const comparators = {
  siempre: () => -1, nunca: () => 1, iguales: () => 0, normal: (a, b) => a - b, inverso: (a, b) => b - a,
  booleano: (a, b) => a > b, azar: () => rnd() - 0.5,
};
for (const [name, f] of Object.entries(comparators)) for (const n of [2, 3, 4, 5, 6, 7, 8, 9, 10, 12]) {
  const list = Array.from({ length: n }, () => Math.floor(rnd() * 20)); const out = [];
  for (const method of ['sort', 'toSorted']) {
    state = 7 + n;
    let log = '';
    const r = [...list][method]((a, b) => { log += a + ',' + b + ' '; return f(a, b); });
    out.push(log + '=> ' + r);
  }
  console.log(name, n, out[0] === out[1] ? 'igual ' + out[0] : out.join(' | '));
}
const holes = [3, , 1, undefined, 2];
for (const method of ['sort', 'toSorted']) {
  let log = '';
  const r = [3, , 1, undefined, 2][method]((a, b) => { log += a + ',' + b + ' '; return a - b; });
  console.log(method, log, r);
}
const like = { length: 4, 0: 'd', 1: 'b', 3: 'a' };
for (const method of ['sort', 'toSorted']) {
  let log = '';
  const r = Array.prototype[method].call({ ...like }, (a, b) => { log += a + ',' + b + ' '; return a < b ? -1 : 1; });
  console.log(method, log, r);
}
