// `call`, `apply`, `Reflect.apply`, las funciones atadas, `arguments` y `...resto` desde código ya traducido.
const hot = (f, n = 400) => { let last; for (let i = 0; i < n; i++) last = f(i); return last; };
const attempt = (f) => { try { return f(); } catch (e) { return `${e.name}: ${e.message}`; } };
const who = function (...args) { return [this?.id ?? typeof this, ...args]; }, strict = function (a, b) { 'use strict'; return [this, a, b, arguments.length]; }, sloppy = function (a) { return [typeof this, this === globalThis, a]; };
const o = { id: 'o' };
console.log(hot(() => who.call(o, 1, 2)), hot(() => strict.call()), hot(() => strict.call(null)), hot(() => strict.call(1, 2)), hot(() => sloppy.call('a', 1)), hot(() => sloppy.call()), hot(() => sloppy.call(null, 2)));
console.log(hot(() => who.apply(o, [1, 2])), hot(() => strict.apply()), hot(() => strict.apply(1)), hot(() => strict.apply(1, null)), hot(() => strict.apply(1, undefined)), hot(() => sloppy.apply(5, [1, 2, 3])), hot(() => strict.apply(1, [1, 2, 3, 4], 5)));
console.log(hot(() => Reflect.apply(strict, 1, [2])), hot(() => attempt(() => Reflect.apply(strict, 1))), hot(() => attempt(() => Reflect.apply(strict))), hot(() => attempt(() => Reflect.apply(1, 2, []))), hot(() => attempt(() => Reflect.apply(strict, 1, null))));
// Encadenadas.
const { call, apply, bind } = Function.prototype;
console.log(hot(() => call.call(strict, 1, 2)), hot(() => call.call.call(strict, 1, 2)), hot(() => call.apply(strict, [1, 2, 3])), hot(() => apply.call(strict, 1, [2, 3])), hot(() => apply.apply(strict, [1, [2, 3]])), hot(() => call.bind(strict)(1, 2)), hot(() => call.bind(strict, 1)(2)), hot(() => apply.bind(strict, 1)([2, 3])), hot(() => Reflect.apply(call, strict, [1, 2])));
const slice = call.bind([].slice); console.log(hot(() => slice([1, 2, 3], 1)), hot(() => [].slice.call({ length: 2, 0: 'a', 1: 'b' })), hot(() => Math.max.apply(null, [3, 9, 2])), hot(() => call.call([].join, [1, 2], '-')));
// Lo que no se puede llamar: el mensaje de siempre.
for (const bad of [undefined, null, 5, 'x', {}, []]) console.log(hot(() => attempt(() => call.call(bad, 1))), hot(() => attempt(() => apply.call(bad, 1, [1]))), hot(() => attempt(() => bad.call(1))), hot(() => attempt(() => bind.call(bad))));
// Una clase, una generadora, una asíncrona, un proxy y una de las de `Proxy` revocado.
const revoked = Proxy.revocable(() => 1, {}); revoked.revoke();
for (const f of [class K { }, function* () { yield this; }, async function () { return this; }, new Proxy(strict, {}), new Proxy(strict, { apply: (...all) => all.length }), revoked.proxy, Date, Symbol, (a, b) => [a, b]]) {
  const show = (r) => typeof r?.next === 'function' ? r.next() : r instanceof Promise ? 'promesa' : typeof r === 'string' && /GMT/.test(r) ? 'fecha' : typeof r === 'symbol' ? 'símbolo' : r;
  const bound = attempt(() => bind.call(f, 'yo', 'fijo'));
  console.log(hot(() => attempt(() => show(f.call('yo', 1)))), hot(() => attempt(() => show(f.apply('yo', [1, 2])))), hot(() => attempt(() => show(bound(3)))));
}
// Atadas.
const one = strict.bind('t'), two = strict.bind('t', 'a'), three = two.bind('otro', 'b'), lots = who.bind(o, ...Array.from({ length: 30 }, (_, i) => i));
console.log(hot(() => one()), hot(() => one(1, 2, 3)), hot(() => two('b')), hot(() => three('c')), hot(() => lots(30, 31)).length, hot(() => sloppy.bind(7)()), hot(() => sloppy.bind()(1)));
console.log(hot(() => one.call('nadie', 1)), hot(() => two.apply('nadie', [5])), hot(() => three.call()), hot((i) => who.bind({ id: i })(i)), hot(() => [1, 2].map(two)), hot(() => [1, 2].map(who, o)).length);
class K { constructor(...a) { this.a = a; this.t = new.target === K; } } const BK = K.bind(null, 1); console.log(hot(() => new BK(2)), hot(() => attempt(() => BK(2))), hot(() => new BK(3) instanceof BK));
// La misma llamada con funciones atadas distintas, y una atada a otra que cambia.
const bounds = Array.from({ length: 9 }, (_, i) => (i % 2 ? strict : who).bind(i, i)); console.log(hot((i) => bounds[i % 9](i), 900));
let box = { f: who.bind(o, 1) }; const go = (x) => box.f(x); hot(go); box.f = strict.bind(2, 3); console.log(go(4), hot(go)); box.f = 3; console.log(attempt(() => go(1))); box = { f: who.bind(box) }; console.log(hot(go));
// Listas que no son arrays corrientes.
const holes = [1, , 3], getters = { length: 2, get 0() { return 'cero'; }, get 1() { return 'uno'; } }, typed = new Uint8Array([7, 8]); const sub = new (class extends Array { })(1, 2, 3); const stretched = [1]; stretched.length = 3;
for (const list of [holes, getters, typed, sub, stretched, { length: '2', 0: 'a' }, { length: -1 }, {}, (function () { return arguments; })(1, 2), new Proxy([1, 2], {}), 'ab', 5, Symbol('s'), { length: 2 ** 33 }, { get length() { throw new Error('largo'); } }]) console.log(hot(() => attempt(() => who.apply(o, list))), attempt(() => Reflect.apply(strict, 1, list)));
Array.prototype[1] = 'del prototipo'; console.log(hot(() => who.apply(o, holes)), hot(() => who.call(o, ...holes))); delete Array.prototype[1];
const long = Array.from({ length: 50000 }, (_, i) => i); const count = function () { return arguments.length; }, last = (...all) => all.at(-1);
console.log(hot(() => count.apply(null, long), 20), hot(() => last(...long), 20), hot(() => Math.max.apply(null, long), 5), hot(() => count.call(null, ...long, 1), 20), String.fromCharCode.apply(null, long.slice(60, 70)));
console.log(attempt(() => count.apply(null, { length: 2 ** 31 })), hot(() => who.call(o, 1)));
// `arguments` y `...resto` que solo se pasan a otra.
const pass = function () { return strict.apply(this, arguments); }, passRest = function (a, ...r) { return strict.apply(a, r); }, spreadRest = (...r) => strict.call(1, ...r), plain = (a, ...r) => who(a, ...r), spreadArguments = function () { return who(...arguments); };
console.log(hot(() => pass.call('p', 1, 2, 3)), hot(() => passRest(1, 2, 3)), hot(() => passRest()), hot(() => spreadRest(1, 2, 3)), hot(() => spreadRest()), hot(() => plain(1)), hot(() => plain(1, 2, 3)), hot(() => spreadArguments(1, {}, 'x')));
const changes = function (a) { a = 'cambiado'; return who.apply(o, arguments); }, changesStrict = function (a) { 'use strict'; a = 'cambiado'; return who.apply(o, arguments); }, defaults = function (a = 5) { return who.apply(o, arguments); }; console.log(hot(() => changes(1, 2)), hot(() => changesStrict(1, 2)), hot(() => defaults()), hot(() => defaults(undefined, 1)));
const reads = function (...r) { const t = who.apply(o, r); return [t.length, r.length, r[0]]; }, twice = function () { return [who.apply(o, arguments), who.apply(o, arguments), strict.call(1, ...arguments)]; }, reassigned = function (...r) { r = [9]; return who.apply(o, r); }, inner = function () { return (() => who.apply(o, arguments))(); }, branch = function (...r) { if (r.length > 1) return 'muchos'; return who(...r); };
console.log(hot(() => reads(1, 2)), hot(() => twice(1)), hot(() => reassigned(1)), hot(() => inner(1, 2)), hot(() => branch(1)), hot(() => branch(1, 2)));
const same = function (...r) { const f = { apply: (self, list) => list, call: (self, ...list) => list }; return [f.apply(0, r) === f.apply(1, r), f.call(0, ...r) === r, f.apply(0, r)]; }; console.log(hot(() => same(1, 2)));
const notOne = function () { return attempt(() => o.nada.apply(o, arguments)) + attempt(() => o.id.apply(o, arguments)); }, notTwo = function (...r) { return [attempt(() => apply.apply(5, r)), attempt(() => who.apply(...r))]; }; console.log(hot(() => notOne(1)), hot(() => notTwo(o, [3])));
const notCallable = function (f) { try { return f.apply(1, arguments); } catch (e) { return e.message; } }, notSpread = function (f, ...r) { try { return f(...r); } catch (e) { return e.message; } }; console.log(hot(() => notCallable(3)), hot(() => notCallable({ apply })), hot(() => notSpread(3, 1)), hot(() => notSpread({}, 1)));
const gen = function* (...r) { yield who(...r); yield who.apply(o, r); yield who.call(o, ...r); }, genArguments = function* () { yield 1; yield who.apply(o, arguments); }; console.log(hot(() => [...gen(1, 2)]), hot(() => [...genArguments(3)]));
// El orden: la función, los sueltos, lo que se reparte y al final la llamada.
let order = ''; const mark = (x, v) => (order += x, v), each = { *[Symbol.iterator]() { order += 'i'; yield 1; order += 'f'; } };
console.log(hot(() => { order = ''; mark('a', who).call(mark('b', o), mark('c', 1), ...mark('d', each)); mark('A', who)(mark('B', 1), ...mark('C', each)); return order; }), hot(() => { order = ''; who.apply(mark('1', o), (mark('2'), { get length() { return mark('3', 1); }, get 0() { return mark('4', 1); } })); return order; }));
const tail = [1, 2]; console.log(hot(() => who(tail.length = 2, ...tail, (tail.length = 1))), hot(() => { const l = [1, 2, 3]; return who(l.pop(), ...l); }), hot(() => who(...[1, 2], ...[3], 4, ...'ab')), hot(() => who(...new Set([1, 1, 2]))), hot(() => attempt(() => who(...undefined))), hot(() => attempt(() => who(1, ...5))), hot(() => attempt(() => who(...{}))));
// Errores, recursión y `caller` a través de ellas.
const thrower = function (x) { throw new Error('dentro ' + x); }; console.log(hot((i) => attempt(() => thrower.call(0, i))), hot((i) => attempt(() => thrower.apply(0, [i]))), hot((i) => attempt(() => thrower.bind(0, i)())), hot(function (i) { return attempt(() => Reflect.apply(thrower, 0, [i])); }));
const down = function (n) { return n ? down.call(this, n - 1) + 1 : 0; }, downApply = function (n) { return arguments[0] ? downApply.apply(this, [n - 1]) + 1 : 0; }, forward = function (n) { return n.v-- > 0 ? forward.apply(this, arguments) + 1 : 0; }, bound = ((n) => n ? bound(n - 1) + 1 : 0).bind(); console.log(hot(() => down(50)), down(3000), downApply(3000), forward({ v: 3000 }), bound(3000));
const forever = function () { return forever.call(this) + 1; }, foreverBound = function () { return foreverBound.bound() + 1; }, foreverArguments = function () { return foreverArguments.apply(this, arguments) + 1; }; foreverBound.bound = foreverBound.bind(1); console.log(attempt(forever), attempt(foreverBound), attempt(() => foreverArguments(1, 2, 3)), attempt(() => hot(() => forever.call(1))), down(50));
function callerOf() { return callerOf.caller === null ? null : callerOf.caller?.name; } function byCall() { return callerOf.call(); } function byApply() { return callerOf.apply(0, [1]); } function byBound() { return callerOf.bind()(); } function byGetter() { return { get x() { return callerOf(); } }.x; } function direct() { return callerOf(); } console.log(hot(byCall), hot(byApply), hot(byBound), hot(byGetter), hot(direct));
// Con el recolector de por medio, y lo que se guarda después de la llamada.
const keep = function (...r) { return () => r; }; const kept = hot((i) => { const f = keep.call(null, { i }, ...[{ j: i }]); if (i % 100 === 0) globalThis.gc?.(); return f; }); console.log(kept());
// La página cambia `call` y `apply` a mitad, y cómo se recorren los arrays.
const useCall = (i) => who.call(o, i), useApply = function () { return who.apply(o, arguments); }, useSpread = (...r) => who(...r), useSpreadCall = (...r) => who.call(o, ...r); hot(useCall); hot(() => useApply(1)); hot(() => useSpread(1, 2)); hot(() => useSpreadCall(1, 2));
who.call = (...all) => ['propio', ...all.slice(1)]; console.log(useCall(1), hot(useCall), useSpreadCall(1, 2)); delete who.call; console.log(useCall(1), useSpreadCall(1, 2));
Function.prototype.call = function (...all) { return ['cambiado', all.length]; }; Function.prototype.apply = function (self, list) { return ['cambiado', list, Object.prototype.toString.bind(list)()]; };
console.log(useCall(1), hot(useCall), useApply(1, 2), hot(() => useApply(1, 2)), useSpreadCall(1, 2)); Function.prototype.call = call; Function.prototype.apply = apply; console.log(useCall(1), useApply(1), hot(() => useApply(1, 2)));
const values = Array.prototype[Symbol.iterator], step = Object.getPrototypeOf([][Symbol.iterator]()), { next } = step;
Array.prototype[Symbol.iterator] = function* () { for (let i = this.length; i-- > 0;) yield this[i]; }; console.log(useSpread(1, 2, 3).join(), hot(() => useSpread(1, 2, 3)).join(), useSpreadCall(1, 2).join(), useApply(1, 2).join());
Array.prototype[Symbol.iterator] = undefined; console.log(attempt(() => useSpread(1, 2)), attempt(() => useSpreadCall(1))); Array.prototype[Symbol.iterator] = values; console.log(useSpread(1, 2).join());
step.next = function () { const r = next.call(this); if (!r.done) r.value *= 10; return r; }; console.log(useSpread(1, 2).join(), useSpreadCall(1, 2).join()); step.next = next; console.log(hot(() => useSpread(1, 2)).join(), hot(() => useSpreadCall(1, 2)).join());
