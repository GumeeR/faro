// Argumentos y elementos que cambian el array mientras el método está trabajando con él.
const attempt = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, e.name + ':', e.message); }
};
const when = (action, value = 0) => ({
  valueOf() { action(); return value; },
  toString() { action(); return String(value); },
});

attempt('splice que encoge', () => {
  const a = [1, 2, 3, 4, 5];
  return [a.splice(when(() => { a.length = 2; }, 1), 3, 'x'), a];
});
attempt('splice que crece', () => { const a = [1, 2]; return [a.splice(0, when(() => a.push(3, 4), 1), 'x'), a]; });
attempt('indexOf que encoge', () => { const a = [1, 2, 3]; return [a.indexOf(3, when(() => { a.length = 1; })), a]; });
attempt('indexOf que crece', () => { const a = [1, 2]; return a.indexOf(3, when(() => a.push(3))); });
attempt('includes que encoge', () => {
  const a = [1, 2, 3];
  return a.includes(undefined, when(() => { a.length = 1; }));
});
attempt('lastIndexOf que encoge', () => {
  const a = [1, 2, 3, 1];
  return a.lastIndexOf(1, when(() => { a.length = 2; }, 3));
});
attempt('fill que congela', () => { const a = [1, 2]; return a.fill(0, when(() => Object.freeze(a))); });
attempt('copyWithin que encoge', () => {
  const a = [1, 2, 3, 4];
  return [a.copyWithin(0, when(() => { a.length = 3; }, 1)), a.length];
});
attempt('join que cambia', () => {
  const a = [1, 2, 3];
  a[0] = when(() => { a[1] = 'z'; a.length = 2; }, 'y');
  return a.join();
});
attempt('join con separador que cambia', () => {
  const a = [1, 2, 3];
  return a.join(when(() => { a.length = 1; }, '-'));
});
attempt('concat que cambia', () => {
  const a = [1, 2, 3], b = [4, 5];
  Object.defineProperty(b, 0, { get() { a.length = 0; b[1] = 'cambiado'; b[2] = 'tarde'; return 'get'; } });
  return [a.concat(b), a, b.length];
});
attempt('flat que cambia', () => {
  const a = [[1], [2], [3]];
  Object.defineProperty(a[0], 0, { get() { a[1] = 'otro'; return 1; } });
  return a.flat();
});
attempt('sort con getters', () => {
  const a = [3, 1, 2];
  Object.defineProperty(a, 1, { get: () => 0, set(v) { console.log('  set', v); }, configurable: true });
  return a.sort();
});
attempt('sort que hace crecer', () => {
  const a = [3, 1, 2];
  a.sort((x, y) => { if (a.length < 6) a.push(9); return x - y; });
  return a;
});
attempt('sort con error', () => {
  const a = [3, 1, 2];
  try { a.sort(() => { throw new Error('no'); }); } catch {}
  return a;
});
attempt('toSorted que cambia', () => {
  const a = [3, 1, 2];
  return [a.toSorted((x, y) => { a.length = 0; return x - y; }), a];
});
attempt('map que congela', () => { const a = [1, 2, 3]; return a.map(x => { Object.freeze(a); return x; }); });
attempt('forEach que borra', () => {
  const a = [1, 2, 3, 4], seen = [];
  a.forEach((x, i) => { seen.push(x); delete a[i + 1]; });
  return seen;
});
attempt('forEach que pone', () => {
  const a = [1, , 3], seen = [];
  a.forEach((x, i) => { seen.push(x); a[1] = 'nuevo'; });
  return seen;
});
attempt('reduce que vacía', () => { const a = [1, 2, 3]; return a.reduce((s, x) => { a.length = 0; return s + x; }); });
attempt('every que se convierte en lista de propiedades', () => {
  const a = [1, 2, 3];
  return a.every((x, i) => { if (i === 0) a[1000000] = 1; return true; });
});
attempt('Array.from que cambia', () => {
  const a = [1, 2, 3];
  return Array.from(a, x => { a.push(x + 10); return a.length > 8 ? a.length = 0 : x; });
});
attempt('propagar que cambia', () => {
  const a = [1, 2, 3];
  const it = a[Symbol.iterator]();
  it.next();
  a.push(4);
  return [...it];
});
attempt('for-of que desplaza', () => {
  const a = [1, 2, 3, 4], seen = [];
  for (const x of a) { seen.push(x); a.shift(); }
  return seen;
});
attempt('unshift en uno cerrado', () => Object.preventExtensions([1]).unshift(0));
attempt('push en uno sellado', () => Object.seal([1]).push(2));
attempt('push sin longitud escribible', () => {
  const a = Object.defineProperty([1], 'length', { writable: false });
  return a.push(2);
});
attempt('pop en uno congelado', () => Object.freeze([1]).pop());
attempt('pop sin nada, congelado', () => Object.freeze([]).pop());
attempt('shift con no configurable', () => {
  const a = Object.defineProperty([1, 2, 3], 2, { configurable: false });
  try { a.shift(); } catch (e) { return [e.message, a]; }
});
attempt('length con no configurable', () => {
  const a = Object.defineProperty([1, 2, 3, 4], 1, { configurable: false });
  a.length = 0;
  return a;
});
attempt('length en estricto', () => {
  'use strict';
  const a = Object.defineProperty([1, 2, 3, 4], 1, { configurable: false });
  a.length = 0;
});
attempt('reverse con getter', () => {
  const a = [1, 2, 3];
  Object.defineProperty(a, 0, { get: () => 'g', set(v) { console.log('  set', v); } });
  return a.reverse().slice(1);
});
attempt('includes con getter', () => {
  const a = [1, 2, 3];
  Object.defineProperty(a, 0, { get() { a.length = 1; return 0; } });
  return [a.includes(undefined), a.length];
});
attempt('prototipo con elementos', () => {
  Array.prototype[1] = 'del prototipo';
  try {
    return [
      [1, , 3].map(x => x), [1, , 3].join(), [1, , 3].indexOf('del prototipo'), [...[1, , 3]], [3, , 1].sort(),
      [1, , 3].flat(), [, , ,].concat(),
    ];
  } finally { delete Array.prototype[1]; }
});
