// Lo que comparten los programas de `indexedDB`.
const L = (...x) => log(...x.map((y) => (typeof y === 'string' ? y : y instanceof DOMStringList ? 'DSL' + JSON.stringify([...y]) : y instanceof Error || y instanceof DOMException ? `${y.name}: ${y.message}` : y?.[Symbol.toStringTag]?.startsWith('IDB') ? y[Symbol.toStringTag] : y)));
/** Apunta lo que da una función, o el error que lanza. */
const t = (n, f) => { try { const v = f(); L(n, '=>', v); return v; } catch (x) { L(n, '!!', x); } };
/** Una escucha que apunta el suceso. */
const ev = (n) => (x) => L('·', n, x.type, x.constructor.name, x.bubbles, x.cancelable, x.target?.constructor.name, x.currentTarget?.constructor.name, x.oldVersion, x.newVersion, x.eventPhase);
/** Una petición como promesa. Lo que falla no estropea la transacción. */
const P = (q) => new Promise((ok) => { q.onsuccess = () => ok(q.result); q.onerror = (x) => { x.preventDefault(); x.stopPropagation(); ok(q.error); }; });
const fin = (x) => new Promise((ok) => { x.addEventListener('complete', () => ok('complete')); x.addEventListener('abort', () => ok('abort')); });
const borra = (n) => new Promise((ok) => { const r = indexedDB.deleteDatabase(n); r.onsuccess = r.onerror = ok; });
/** Una base nueva, con lo que ponga `f`. */
const nueva = async (n, f, v = 1) => { await borra(n); return new Promise((ok, mal) => { const r = indexedDB.open(n, v); r.onupgradeneeded = (x) => f(r.result, r.transaction, x); r.onsuccess = () => ok(r.result); r.onerror = () => mal(r.error); }); };
const abre = (n, v, f = () => {}) => new Promise((ok, mal) => { const r = indexedDB.open(n, v); r.onupgradeneeded = (x) => f(r.result, r.transaction, x); r.onsuccess = () => ok(r.result); r.onerror = () => mal(r.error); });
