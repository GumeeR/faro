// `Error.captureStackTrace` y la propiedad `stack`.
const lines = s => (typeof s === 'string' ? s : String(s));
function here() { const o = { name: 'Mío', message: 'texto' }; Error.captureStackTrace(o); return o; }
console.log(lines(here().stack));
console.log(Object.keys(here()), typeof Object.getOwnPropertyDescriptor(here(), 'stack'));
function helper() { const o = {}; Error.captureStackTrace(o, helper); return o; }
function user() { return helper(); }
console.log(lines(user().stack));
function unrelated() { }
function notCalled() { const o = {}; Error.captureStackTrace(o, unrelated); return o; }
console.log(lines(notCalled().stack));
class Custom extends Error { constructor(m) { super(m); Error.captureStackTrace(this, Custom); } }
function thrower() { return new Custom('propio'); }
console.log(lines(thrower().stack));
class Named extends Error { constructor(m) { super(m); this.name = 'Named'; Error.captureStackTrace(this); } }
console.log(lines(new Named('n').stack));
for (const bad of [undefined, null, 1, 'x']) try {
  console.log(Error.captureStackTrace(bad));
} catch (e) { console.log(e.name, e.message); }
try { Error.captureStackTrace(Object.freeze({})); } catch (e) { console.log(e.name, e.message); }
const e = new Error('a');
e.stack = 'puesta a mano';
console.log(e.stack, Object.hasOwn(e, 'stack'));
delete e.stack;
console.log(e.stack, 'stack' in e);
const child = Object.create(new Error('padre'));
console.log(lines(child.stack).slice(0, 12), Object.hasOwn(child, 'stack'));
child.stack = 'del hijo';
console.log(child.stack);
console.log(
  typeof Error.captureStackTrace,
  Error.captureStackTrace.length,
  Error.stackTraceLimit,
  Object.getOwnPropertyDescriptor(Error, 'stackTraceLimit').enumerable,
);
const withStack = JSON.stringify(new Error('x'));
console.log(withStack, JSON.stringify(Object.assign(new Error('x'), { code: 1 })));
const copy = { ...new Error('x') };
console.log(copy);
console.log(
  lines(new AggregateError([], 'ag').stack).slice(0, 18),
  lines(Object.assign(new RangeError('r'), { message: 'cambiado' }).stack).slice(0, 14),
);
let first;
try { null.x; } catch (e) { first = e; }
console.log(lines(first.stack));
try { undefinedVariable; } catch (e) { console.log(lines(e.stack)); }
try { new (class { constructor() { [].reduce((a, b) => a); } })(); } catch (e) { console.log(lines(e.stack)); }
try { eval('('); } catch (e) { console.log(lines(e.stack)); }
try { new Function('return ('); } catch (e) { console.log(lines(e.stack)); }
try { JSON.parse('{'); } catch (e) { console.log(lines(e.stack)); }
