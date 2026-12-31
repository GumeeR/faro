// copyWithin, fill, with, toSpliced, at…: todos los índices raros.
const base = [1, 2, 3, 4, 5];
const odd = [0, 1, 4, 5, 6, -1, -5, -6, NaN, 1.9, -1.9, Infinity, -Infinity, '2', undefined, null, {}, [3]];
const line = (name, f) => console.log(name, odd.map(i => {
  try { return JSON.stringify(f(i)); } catch (e) { return e.name; }
}).join(' '));
line('at', i => base.at(i) ?? null);
line('with', i => base.with(i, 0));
line('slice', i => base.slice(i));
line('slice hasta', i => base.slice(0, i));
line('fill desde', i => [...base].fill(0, i));
line('fill hasta', i => [...base].fill(0, 1, i));
line('copyWithin a', i => [...base].copyWithin(i, 1));
line('copyWithin desde', i => [...base].copyWithin(0, i));
line('copyWithin hasta', i => [...base].copyWithin(1, 0, i));
line('splice', i => { const copy = [...base]; return [copy.splice(i), copy]; });
line('splice cuántos', i => { const copy = [...base]; return [copy.splice(1, i, 'x'), copy]; });
line('toSpliced', i => base.toSpliced(i, 1, 'x'));
line('indexOf desde', i => base.indexOf(3, i));
line('lastIndexOf desde', i => base.lastIndexOf(3, i));
line('includes desde', i => base.includes(3, i));
line('flat', i => [1, [2, [3, [4, [5, [6, [7]]]]]]].flat(i));

// Solaparse en los dos sentidos.
const move = (...args) => Array.from({ length: 8 }, (_, i) => i).copyWithin(...args).join('');
console.log(
  move(2, 0), move(0, 2), move(2, 0, 3), move(3, 1, 6), move(1, 3, 8), move(-3, 0), move(0, -3), move(4, 4),
  move(1, 0, 7),
);
const holes = [, 1, , 2, , ,];
console.log(
  [...holes].length, holes.slice().copyWithin(0, 1), holes.toSpliced(0, 1), holes.with(0, 'x'), holes.toReversed(),
);
console.log([, 1].concat([, 2]), [, 1].flat(), [[, 1]].flat(), [1, , 2].fill(0), Array(3).fill().map((_, i) => i));

// Con arrays que cambian de tamaño a mitad.
const shrinking = [1, 2, 3, 4, 5];
console.log(shrinking.map(x => { shrinking.length = 3; return x; }), shrinking);
const growing = [1, 2, 3];
console.log(growing.map(x => { growing.push(x); return x * 2; }), growing);
const cut = [1, 2, 3, 4];
console.log(cut.slice(0, { valueOf() { cut.length = 2; return 4; } }), cut);
const filled = [1, 2, 3];
console.log(filled.fill('x', { valueOf() { filled.length = 1; return 0; } }), filled.length);
const popped = [1, 2, 3];
console.log(popped.filter(x => { popped.pop(); return true; }), popped.length);
const cleared = [3, 1, 2];
console.log(cleared.sort((a, b) => { cleared.length = 0; return a - b; }), cleared);
console.log([5, 1, 4].toSorted((a, b) => a - b), [3, 2, 1].reduceRight((a, x, i, all) => {
  all.pop();
  return a + x;
}, ''));
