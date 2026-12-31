// Quién cierra un iterador que se deja a medias, y quién no.
function source(name, { fails = false, returns = {} } = {}) {
  let n = 0;
  return {
    [Symbol.iterator]() { return this; },
    next() {
      if (fails && n === 1) throw new Error('next de ' + name);
      return { value: n++, done: n > 4 };
    },
    return(value) { console.log('  cierra', name, 'en', n, value); return returns; },
  };
}
const attempt = (name, f) => { try { console.log(name, f()); } catch (e) { console.log(name, '!', String(e)); } };

attempt('for-of con break', () => { for (const x of source('a')) if (x === 1) break; });
attempt('for-of con return', () => { for (const x of source('b')) if (x === 1) return x; });
attempt('for-of con throw', () => { for (const x of source('c')) if (x === 1) throw new Error('mío'); });
attempt('for-of entero', () => { let sum = 0; for (const x of source('d')) sum += x; return sum; });
attempt('for-of con next que falla', () => { for (const x of source('e', { fails: true })); });
attempt('continue a otra etiqueta', () => {
  let rounds = 0;
  outer: for (const x of source('f')) for (const y of source('g')) { if (++rounds > 3) break outer; continue outer; }
  return rounds;
});
attempt('patrón más corto', () => { const [a, b] = source('h'); return [a, b]; });
attempt('patrón más largo', () => { const [a, , , , , e] = source('i'); return [a, e]; });
attempt('patrón con resto', () => { const [a, ...rest] = source('j'); return rest; });
attempt('patrón vacío', () => { const [] = source('k'); });
attempt('patrón cuyo valor por defecto falla', () => {
  const [a = 1, b = (() => { throw new Error('defecto'); })()] = [undefined, undefined][Symbol.iterator] && {
    ...source('l'), next: () => ({ value: undefined, done: false }),
  };
});
attempt('propagar', () => [...source('m')]);
attempt('Array.from', () => Array.from(source('n'), x => { if (x === 2) throw new Error('función'); return x; }));
attempt('new Map', () => new Map(source('o')));
attempt('new Set', () => new Set(source('p')).size);
attempt('Object.fromEntries', () => Object.fromEntries(source('q')));
attempt('Promise.all', () => typeof Promise.all(source('r')).then);
attempt('return que no da un objeto', () => { for (const x of source('s', { returns: 5 })) break; });
attempt('return que no da un objeto, con throw', () => {
  for (const x of source('t', { returns: 5 })) throw new Error('gana este');
});
attempt('return que falla, con throw', () => {
  const it = source('u');
  it.return = () => { throw new Error('de return'); };
  for (const x of it) throw new Error('gana este');
});
attempt('return que falla, con break', () => {
  const it = source('v');
  it.return = () => { throw new Error('de return'); };
  for (const x of it) break;
});
attempt('return que no es una función', () => { const it = source('w'); it.return = 5; for (const x of it) break; });
attempt('return a null', () => { const it = source('x'); it.return = null; for (const x of it) break; return 'bien'; });
attempt('yield*', () => {
  function* outer() { yield* source('y'); }
  const it = outer();
  it.next();
  return [it.return('fuera'), it.next()];
});
attempt('asignar a un patrón que falla', () => {
  const target = { set x(value) { throw new Error('setter'); } };
  [target.x] = source('z');
});
