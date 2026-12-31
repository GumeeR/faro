// Quién hereda `caller` y `arguments`, y quién no los deja leer.
const t = (n, f) => { try { console.log(n, f()); } catch (e) { console.log(n, e.name, e.message.slice(0, 40)); } };
t('max', () => Math.max.caller);
t('max args', () => Math.max.arguments);
t('bound', () => (function () { }).bind().caller);
t('class', () => (class { }).caller);
t('obj', () => Object.create(Function.prototype).caller);
t('proto', () => Function.prototype.caller);
t('proxy', () => new Proxy(function () { }, {}).caller);
const g = Object.getOwnPropertyDescriptor(Function.prototype, 'caller').get;
t('undef', () => g.call(undefined));
t('num', () => g.call(5));
t('len', () => g.length + g.name);
function a() { return a.caller; }
const b = () => a();
t('flecha', b);
function c() { 'use strict'; return a(); }
t('estricta', c);
class K { m() { return a(); } }
t('metodo', () => new K().m());
t('nativa', () => [1].map(a));
t('anidada', () => { function d() { return [1].map(a)[0]; } return d(); });
function r(n) { return n ? r(n - 1) : r.caller === r; }
t('recursiva', () => r(2));
t('global', a);
function s(x) { x = 9; arguments[1] = 'z'; return s.arguments; }
t('args', () => s(1, 2, 3));
function u(n) { return n ? u(n - 1) : u.arguments; }
t('args rec', () => u(2));
t('escribir', () => { a.caller = 5; return a.caller; });
t('estricto escribir', () => { 'use strict'; a.arguments = 5; return a.arguments; });
t('eval', () => eval('a()'));
const set = Object.getOwnPropertyDescriptor(Function.prototype, 'caller').set;
t('set', () => set.call(c, 1));
t('set', () => set.call(a, 1));
t('gen', () => (function* () { }).arguments);
t('gen m', () => ({ m() { } }).m.arguments);
var self = this;
t('ctor', () => { function F() { this.c = F.caller; } function G() { return new F().c; } return G(); });
