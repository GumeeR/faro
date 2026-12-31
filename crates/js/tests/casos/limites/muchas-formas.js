// Un programa con más formas de objetos de las que el motor comparte: cada objeto sigue teniendo solo lo suyo.
const makers = [];
for (let i = 0; i < 1500; i++) makers.push(new Function('v', `return { clave${i}: v, igual: 1 }`));
let wrong = 0;
for (const [i, make] of makers.entries()) {
  const a = make('a'), b = make('b');
  a.solo = 1;
  a['otra' + i] = 2;
  b['otra' + i] = 3;
  delete a.igual;
  b.solo ??= 4;
  if (JSON.stringify([a, b]) !== `[{"clave${i}":"a","solo":1,"otra${i}":2},{"clave${i}":"b","igual":1,"otra${i}":3,"solo":4}]`) wrong++;
}
console.log('distintos:', wrong);

// Con asignaciones a un objeto vacío, y con más propiedades de las que caben en una forma compartida.
const fill = (key) => { const o = {}; o[key] = 1; o.a = 2; o.b = 3; return o; };
const all = Array.from({ length: 1200 }, (_, i) => fill('k' + i));
console.log(all.every((o, i) => Object.keys(o).join() === `k${i},a,b`));
const big = new Function(`return { ${Array.from({ length: 600 }, (_, i) => `p${i}: ${i}`).join(', ')} }`);
const one = big(), two = big();
one.nueva = 1; two.x = 2; two.nueva = 3;
console.log(Object.keys(one).length, Object.keys(two).length, one.nueva, two.nueva, one.x, two.p599);
const it = [1, 2][Symbol.iterator](), first = it.next(), second = it.next();
first.extra = 1; second.extra = 2;
console.log(first, second);
