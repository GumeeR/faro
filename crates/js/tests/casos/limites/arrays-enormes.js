// Longitudes imposibles y arrays gigantes casi vacíos: nada de esto puede reservar lo que dice su longitud.
const t = (name, f) => {
  try { const r = f(); console.log(name, r); } catch (e) { console.log(name, '!', e.name, e.message); }
};
const max = 2 ** 32 - 1;
for (const n of [max, 2 ** 32, -1, 1.5, NaN, '3', null, undefined, 2 ** 53]) {
  t(`new Array(${n})`, () => new Array(n).length);
  t(`length = ${n}`, () => { const a = [1]; a.length = n; return a.length; });
}
t('push en el límite', () => {
  const a = [];
  a.length = max;
  try { a.push('x', 'y'); } catch (e) { return [e.name, e.message, a.length, a[max], a[max + 1]].join(); }
});
t('índice máximo', () => { const a = []; a[max - 1] = 1; a[max] = 2; return [a.length, Object.keys(a)].join(); });
t('índice 2 ** 32', () => { const a = [0]; a[2 ** 32] = 1; return a.length; });
const sparse = []; sparse[4e5] = 'fin'; sparse[5] = 'cinco';
t('indexOf', () => sparse.indexOf('fin')); t('lastIndexOf', () => sparse.lastIndexOf('cinco'));
t('forEach', () => { let n = 0; sparse.forEach(() => n++); return n; });
t('map', () => sparse.map(x => x + '!')[4e5]);
t('filter', () => sparse.filter(() => true));
t('reduce', () => sparse.reduce((a, b) => a + b));
t('some', () => sparse.some(x => x === 'fin'));
t('slice', () => sparse.slice(-1));
t('includes undefined', () => sparse.includes(undefined));
t('flat', () => [sparse].flat().length);
t('spread', () => [...sparse].length);
t('sort', () => {
  const a = [];
  a[3e5] = 2;
  a[2e5] = 1;
  a.sort();
  return [a[0], a[1], a.length, Object.keys(a).length].join();
});
t('reverse', () => { const a = []; a[2e5] = 1; a[0] = 2; a.reverse(); return [a[0], a[2e5]].join(); });
t('splice', () => sparse.splice(5, 1));
t('borrar por longitud', () => { sparse.length = 3; return [sparse.length, Object.keys(sparse).length].join(); });
t('concat', () => {
  const a = [1];
  a.length = 4e5;
  const b = [];
  b.length = 3e5;
  b[7] = 'b';
  const c = a.concat(b);
  return [c.length, c[0], c[4e5 + 7], Object.keys(c).length].join();
});
t('parecido enorme', () => Array.prototype.indexOf.call({ length: 2 ** 53, 3: 'x' }, 'x'));
t('push parecido', () => Array.prototype.push.call({ length: 2 ** 53 - 1 }, 1));
t('pop parecido', () => {
  const o = { length: 2 ** 53, [2 ** 53 - 2]: 'u' };
  return [Array.prototype.pop.call(o), o.length].join();
});
t('length negativa', () => Array.prototype.slice.call({ length: -5, 0: 1 }).length);
t('length NaN', () => Array.from({ length: NaN }).length);
t('splice parecido', () => Array.prototype.splice.call({ length: 2 ** 53 - 1 }, 0, 0, 1));
t('join de vacíos', () => new Array(2e5).join('').length);
t('propagar', () => Math.max(...new Array(1e5).fill(1)));
t('apply', () => Math.max.apply(null, { length: 1e5 }));
t('entries', () => [...new Array(3).entries()].length);
t('copyWithin', () => {
  const a = [1, 2, 3];
  a.length = 2e5;
  a.copyWithin(1e5, 0, 3);
  return [a[1e5], a[1e5 + 2], a.length].join();
});
t('freeze', () => { const a = []; a[1e9] = 1; Object.freeze(a); return Object.isFrozen(a); });
t('Object.keys', () => { const a = []; a[4e9] = 1; a[7] = 1; return Object.keys(a).join(); });
t('for in', () => {
  const a = [];
  a[4e9] = 1;
  a[7] = 1;
  const keys = [];
  for (const k in a) keys.push(k);
  return keys.join();
});
t('delete', () => { const a = [1, 2, 3]; delete a[1]; return [a.length, 1 in a, JSON.stringify(a)].join(); });
