// `stack`: quién llamó a quién, con los nombres que da V8.
const trace = e => e.stack.split('\n').slice(1).map(line => line.trim()).join('\n    ');
const show = (name, f) => {
  try { f(); console.log(name, 'no lanza'); } catch (e) { console.log(name + '\n    ' + trace(e)); }
};
function plain() { throw new Error('x'); }
const arrow = () => plain();
const o = {
  method() { plain(); }, get getter() { return plain(); }, set setter(v) { plain(); }, ['cal' + 'culado']() { plain(); }, [Symbol('sim')]() { plain(); }, field: function () { plain(); }, arrow: () => plain(), async asynchronous() { plain(); }, *generator() { plain(); },
};
class A { constructor() { plain(); } }
class B extends A { constructor() { super(); } }
class C {
  static s() { plain(); }
  m() { plain(); }
  get g() { return plain(); }
  static get sg() { return plain(); }
  #p() { plain(); }
  p() { this.#p(); }
  f = plain();
}
class D { static x = 1; static { this.m = () => plain(); } n() { return super.toString === 1 ? 0 : plain(); } }
class E extends C { constructor() { try { super(); } catch { } } }
show('función', plain);
show('flecha', () => arrow());
show('método', () => o.method());
show('get', () => o.getter);
show('set', () => { o.setter = 1; });
show('calculado', () => o.calculado());
show('símbolo', () => o[Object.getOwnPropertySymbols(o)[0]]());
show('campo', () => o.field());
show('flecha en objeto', () => o.arrow());
show('generadora', () => o.generator().next());
show('constructor', () => new A());
show('super', () => new B());
show('estático', () => C.s());
show('en prototipo', () => C.prototype.m());
show('campo de clase', () => new C());
show('get estático', () => C.sg);
show('en bloque estático', () => D.m());
show('método de instancia', () => new D().n());
show('sin receptor', () => (0, o.method)());
show('otro receptor', () => o.method.call({ a: 1 }));
show('receptor primitivo', () => o.method.call(5));
show('receptor null', () => o.method.call(null));
show('en un array', () => [o.method][0]());
show('alias', () => { const p = { otro: o.method }; p.otro(); });
show('ligada', () => plain.bind(null)());
show('ligada con nombre', () => o.method.bind(o)());
show('map', () => [1].map(plain));
show('map con función propia', () => [1].map(x => plain(x)));
show('sort', () => [1, 2].sort(() => plain()));
show('forEach', () => new Map([[1, 1]]).forEach(function each() { plain(); }));
show('replace', () => 'a'.replace('a', () => plain()));
const text = { toString() { plain(); } };
show('toString', () => `x${text}`);
show('valueOf', () => +{ valueOf() { return plain(); } });
show('toPrimitive', () => +{ [Symbol.toPrimitive]() { return plain(); } });
show('iterador', () => [...{ [Symbol.iterator]() { return plain(); } }]);
show('next', () => [...{ [Symbol.iterator]: () => ({ next() { return plain(); } }) }]);
show('proxy', () => new Proxy({}, { get() { return plain(); } }).x);
show('apply', () => plain.apply(null, []));
show('Reflect.construct', () => Reflect.construct(A, []));
show('JSON', () => JSON.stringify({ toJSON() { plain(); } }));
show('Array.from', () => Array.from([1], () => plain()));
show('anónima', () => (function () { plain(); })());
show('anónima en una variable', () => { const named = function () { plain(); }; named(); });
show('inmediata', () => (() => { plain(); })());
show('por defecto', () => ((a = plain()) => a)());
show('eval', () => eval('plain()'));
show('eval con función', () => eval('(function dentro() { plain(); })()'));
show('new Function', () => new Function('f', 'f()')(plain));
show('recursiva', () => { (function down(n) { if (n) down(n - 1); else plain(); })(20); });
Error.stackTraceLimit = 3;
show('límite 3', () => { (function down(n) { if (n) down(n - 1); else plain(); })(5); });
Error.stackTraceLimit = 0;
show('límite 0', plain);
Error.stackTraceLimit = 'x';
try { plain(); } catch (e) { console.log(e.stack, Object.hasOwn(e, 'stack')); }
Error.stackTraceLimit = 10;
show('de vuelta', plain);
o.asynchronous().catch(e => console.log('asíncrona\n    ' + trace(e)));
(async function outer() {
  await null;
  await (async function inner() { await null; plain(); })();
})().catch(e => console.log('asíncronas anidadas\n    ' + trace(e)));
(async () => {
  const f = async () => { await 1; throw new Error('y'); };
  await f();
})().catch(e => console.log('flecha asíncrona\n    ' + trace(e)));
Promise.resolve().then(plain).catch(e => console.log('then\n    ' + trace(e)));
Promise.resolve().then(function named() { plain(); }).catch(e => console.log('then con nombre\n    ' + trace(e)));
new Promise(() => plain()).catch(e => console.log('ejecutor\n    ' + trace(e)));
