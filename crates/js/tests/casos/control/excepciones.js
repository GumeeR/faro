class Custom extends Error { constructor(m, code) { super(m); this.name = 'Custom'; this.code = code; } }
const thrower = k => {
  switch (k) {
    case 0: throw new Custom('propio', 7);
    case 1: throw new TypeError('tipo');
    case 2: throw 'texto';
    case 3: null.x;
    case 4: return 'bien';
  }
};
const classify = k => {
  try { return thrower(k); } catch (e) {
    if (e instanceof Custom) return e.code;
    if (e instanceof TypeError) return e.message;
    throw e;
  }
};
for (let k = 0; k < 5; k++) try { console.log(k, classify(k)); } catch (e) { console.log(k, 'pasa', e); }
try {
  try { throw new Error('dentro'); } catch (e) { throw new Error('fuera', { cause: e }); }
} catch (e) { console.log(e.message, e.cause.message, Object.getOwnPropertyDescriptor(e, 'cause')); }
const { message, name } = (() => { try { undeclared; } catch (e) { return e; } })();
console.log(name, message);
try { throw { toString() { return 'obj'; } }; } catch (e) { console.log(`${e}`); }
let depth = 0;
const deep = n => { if (n === 0) throw new Error('hondo'); try { deep(n - 1); } finally { depth++; } };
try { deep(50); } catch (e) { console.log(e.message, depth); }
try { [1, 2, 3].forEach(x => { if (x === 2) throw x; }); } catch (e) { console.log('desde forEach', e); }
try { JSON.parse('{"a":1}', () => { throw new Error('reviver'); }); } catch (e) { console.log(e.message); }
try { [3, 2, 1].sort(() => { throw new Error('sort'); }); } catch (e) { console.log(e.message); }
try { new Proxy({}, { get() { throw new Error('trampa'); } }).x; } catch (e) { console.log(e.message); }
try { `${{ toString() { throw new Error('toString'); } }}`; } catch (e) { console.log(e.message); }
try { for (const x of { [Symbol.iterator]() { throw new Error('iterador'); } }); } catch (e) { console.log(e.message); }
try { ({ get a() { throw new Error('get'); } }).a; } catch (e) { console.log(e.message); }
const { a = 1 } = (() => { try { return { a: undefined }; } catch { } })();
console.log(a);
try { eval('throw 5'); } catch (e) { console.log(e); }
try { eval('('); } catch (e) { console.log(e.name, e instanceof SyntaxError); }
for (const [m, f] of Object.entries({
  'propiedad de undefined': () => { let u; u.x; },
  'llamar a undefined': () => { let u; u(); },
  'no iterable': () => { const [a] = 5; },
  'spread': () => Math.max(...5),
  'spread objeto': () => [...{}],
  'in': () => 'a' in 'b',
  'new': () => new 5,
  'no definida': () => nope,
  'const': () => { const c = 1; c = 2; },
  'BigInt': () => 1n + 1,
  'desestructurar null': () => { const { a } = null; },
  'desestructurar undefined': (({ a }) => a),
  'radix': () => (1).toString(99),
  'array': () => new Array(-1),
  'repeat': () => 'a'.repeat(-1),
  'uri': () => decodeURI('%'),
  'json': () => JSON.parse('{a}'),
  'ciclo': () => { const o = {}; o.o = o; JSON.stringify(o); },
  'símbolo': () => Symbol() + 1,
})) try { f(); console.log(m, 'ok'); } catch (e) { console.log(m + ':', e.name, e.message.split('\n')[0]); }
