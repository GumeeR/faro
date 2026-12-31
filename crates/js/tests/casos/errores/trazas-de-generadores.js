// Las trazas de los errores que salen de un generador.
const at = f => {
  try { f(); } catch (e) {
    const l = e.stack.split('\n');
    console.log(l[0], '|', l.slice(1, 3).map(x => x.slice(0, x.indexOf(' (')).trim()).join(' | '));
  }
};
function* foo() { throw new Error('x'); }
const o = { *bar() { throw new Error('x'); } };
at(() => foo().next());
at(() => o.bar().next());
at(() => (function* () { throw new Error('x'); })().next());
at(() => { const v = function* () { throw new Error('x'); }; v().next(); });
at(() => [...foo()]);
at(() => { for (const x of foo()); });
at(() => { const g = foo(); g.return.call(1); });
at(() => new Map([foo()]));
at(() => new WeakMap([[1, 1]]));
class K { *m() { throw new Error('x'); } static *s() { throw new Error('x'); } }
at(() => new K().m().next());
at(() => K.s().next());
at(() => foo().throw(new Error('y')));
at(() => { const g = foo(); g.foo(); });
at(() => { ({}).x.y; });
at(() => { foo().next.call({}); });
(async function* ag() {
  throw new Error('z');
})().next().catch(e => console.log(
  e.stack.split('\n').slice(1, 3).map(x => x.slice(0, x.indexOf(' (')).trim()).join(' | '),
));
at(() => { 'use strict'; Object.freeze(foo()).x = 1; });
at(() => { 'use strict'; Object.freeze(new K()).x = 1; });
at(() => { 'use strict'; Object.freeze(new Map()).x = 1; });
