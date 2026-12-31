// Llamadas entre funciones ya traducidas a código máquina: argumentos de menos, de más y a funciones con más registros que quien llama.
const repeat = (f, n = 300) => { let last; for (let i = 0; i < n; i++) last = f(i); return last; };
function many(a, b, c, d, e, f, g, h, i, j, k, l) { return [a, b, c, d, e, f, g, h, i, j, k, l].map(String).join(); }
function few(i) { return many(i); }
console.log(repeat(few), many(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12));
function deep(n, a, b, c, d, e, f) { return n === 0 ? [a, b, c, d, e, f].map(String).join() : deep(n - 1, { n }); }
console.log(deep(5), deep(200).length, deep(3000).length);
function one(a) { return a; }
console.log(repeat((i) => one({ i }, { sobra: i }, [i], 'x' + i).i));
// Los argumentos juntos, `this` y la función misma se sueltan al volver.
const rest = (...all) => all.length; const both = (a, ...all) => [a, all.length];
console.log(repeat((i) => rest(i, {}, [])), repeat((i) => both({}, i, i)[1]));
const o = { v: 7, get() { return this?.v; } }, { get } = o;
console.log(repeat(() => o.get()), repeat(() => { try { return get(); } catch (e) { return e.name; } }));
console.log(repeat((i) => (() => i)() + ((x) => x * 2)(i)));
// La función a la que se llama cambia, o deja de serlo.
let target = (x) => x + 1; const through = (x) => target(x);
repeat(through); target = (x, y) => [x, y]; console.log(String(repeat(through)));
target = 5; try { through(1); } catch (e) { console.log(e.name, e.message); }
target = class { }; try { through(1); } catch (e) { console.log(e.name); }
target = String; console.log(typeof through(1)); target = (x) => x; console.log(through('otra vez'));
// Devolver cada clase de valor, y errores que atraviesan varias.
const values = [1, 1.5, -0, true, null, undefined, 'texto', {}, () => 1, 10n, Symbol('s')], give = (i) => values[i % values.length];
console.log(Array.from({ length: 11 }, (_, i) => { repeat(() => give(i)); return typeof give(i); }).join(), Object.is(give(2), -0));
function fails(n) { if (n === 0) throw new RangeError('abajo'); return fails(n - 1) + 1; }
let caught = 0; for (let i = 0; i < 200; i++) try { fails(i % 7); } catch { caught++; } console.log(caught);
function forever() { return forever() + 1; } try { forever(); } catch (e) { console.log(e.name); } console.log(repeat(few));
// Desde Rust: `map`, `sort` y compañía.
const xs = Array.from({ length: 400 }, (_, i) => (i * 7919) % 401);
console.log(xs.slice().sort((a, b) => a - b).join().length, xs.map((x) => ({ x })).filter(({ x }) => x & 1).reduce((t, { x }) => t + x, 0));
console.log(xs.map((x, i, all, none) => none === undefined && all === xs).every(Boolean));
try { xs.forEach((x) => { if (x === 400) throw new Error('desde dentro'); }); } catch (e) { console.log(e.message); }
