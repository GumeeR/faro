// Una función que pasa sus argumentos a otra después de haber cambiado su variable, o lo que lleva dentro.
const ver = (...x) => console.log(JSON.stringify(x));
function g(...x) { return x.join('|') + '/' + arguments.length; }
const veces = (f) => { let r; for (let i = 0; i < 400; i++) r = f(i); return r; };
function r1(...a) { a = [1]; return g(...a); }
function r2(...a) { if (a_ > 5) a = ['z']; return g(...a); } let a_ = 9;
function r3() { 'use strict'; arguments_ = arguments; return g(...arguments); } var arguments_;
function r4(a) { a = 7; return g(...arguments); }
function r5(a) { 'use strict'; a = 7; return g(...arguments); }
function r6(...a) { a.push(3); return g(...a); }
function r7(...a) { return g.apply(this, a); }
function r8(...a) { a = [8, 9]; return g.apply(null, a); }
function r9() { return g.apply(null, arguments); }
function r10() { arguments[0] = 'x'; return g.apply(null, arguments); }
function r11() { arguments.length = 1; return g.apply(null, arguments); }
function r12(...a) { a.length = 1; return g(...a); }
function r13(a, b) { b = 5; return g.apply(null, arguments); }
function r14(a = 1, ...b) { return g(a, ...b); }
function r15(a, ...b) { return g(...b, a); }
function r16(a, ...b) { return g(a, 'm', ...b); }
function r17(...a) { const h = () => g(...a); return h(); }
function r18() { const h = () => g(...arguments); return h(); }
function r19(...a) { for (let i = 0; i < 2; i++) { if (i) return g(...a); a = [i, i]; } }
function r20(...a) { let r = g(...a); a = ['q']; return r + g(...a); }
function r21(...a) { try { throw 1; } catch { a = ['c']; } return g(...a); }
function r22(...a) { [a] = [['d']]; return g(...a); }
function r23(...a) { ({ a } = { a: ['o', 'p'] }); return g.apply(0, a); }
function r24(...a) { a ||= ['n']; return g(...a); }
function r25(...a) { a &&= ['n']; return g(...a); }
function r26(...a) { for (a of [['f'], ['g']]); return g(...a); }
function r27(...a) { a++; return String(a); }
function* r28(...a) { yield g(...a); a = [0]; yield g(...a); }
function r29(...a) { return [...a].length + g(...a); }
function r30() { var arguments = [4]; return g(...arguments); }
function r31(arguments) { return g(...arguments); }
function r32() { arguments = [4, 5]; return g(...arguments); }
function r33() { arguments = [4, 5]; return g.apply(null, arguments); }
for (const f of [r1, r2, r3, r4, r5, r6, r7, r8, r9, r10, r11, r12, r13, r14, r15, r16, r17, r18, r19, r20, r21, r22, r23, r24, r25, r26, r27, r29, r30, r32, r33]) ver(f.name, veces(() => f('a', 'b', 'c')), veces(() => f()));
ver('r28', veces(() => [...r28(1, 2)])); ver('r31', veces(() => r31([1, 2])));
// Con un `apply` que no es el del lenguaje y cambia lo que recibe.
const malo = { apply(x, args) { args[0] = 'mutado'; return args.length; } };
function m1() { 'use strict'; malo.apply(null, arguments); return g(...arguments); }
function m2(...a) { malo.apply(null, a); return g(...a); }
function m3() { 'use strict'; malo.apply(null, arguments); return g.apply(null, arguments); }
function m4(...a) { malo.apply(null, a); return g.apply(null, a); }
function m5(...a) { a = g.apply(null, a); return a; }
function m6(...a) { a = [g(...a)]; return g(...a); }
function m7() { 'use strict'; const r = g(...arguments); malo.apply(null, arguments); return r + g(...arguments); }
function m8(...a) { const b = a; b[0] = 'b'; return g(...a); }
function m9(...a) { delete a[0]; return g(...a); }
function m10(...a) { const r = []; for (let i = 0; i < 3; i++) { r.push(g(...a)); if (i == 1) a = [i]; } return r.join(); }
function m11(...a) { if (!a.length) a = ['vacio']; return g(...a); }
function m12(...a) { return g(...a, ...a); }
function m13(...a) { return [g(...a), g.apply(null, a), g.call(null, ...a), Reflect.apply(g, null, a)].join(); }
function m14() { return [g(...arguments), g.apply(null, arguments), g.call(null, ...arguments), Reflect.apply(g, null, arguments)].join(); }
class B { constructor(...x) { this.x = x; } } class C extends B { constructor(...a) { a = [1, ...a]; super(...a); } } class D extends B { constructor(...a) { super(...a); a = 3; } }
function m15() { return new C(5).x + '/' + new D(6, 7).x; }
function m16(...a) { a = a.concat('más'); return g(...a); }
function m17(...a) { const o = { m(...b) { b = [b.length]; return g(...b); } }; return o.m(...a); }
async function m18(...a) { await 0; const r = g(...a); a = [1]; await 0; return r + g(...a); }
for (const f of [m1, m2, m3, m4, m5, m6, m7, m8, m9, m10, m11, m12, m13, m14, m15, m16, m17]) ver(f.name, veces(() => f('a', 'b', 'c')), veces(() => f()));
m18(1, 2).then((x) => ver('m18', x));
