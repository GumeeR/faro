// `new Function`: siempre ve solo el ámbito global.
var g = 'global';
(function () { var g = 'local'; console.log(new Function('return g')(), Function('a', 'b', 'return a + b')(1, 2)); })();
const f = new Function('a, b', 'c = 5', '...rest', 'return [a, b, c, rest]');
console.log(f(1, 2), f(1, 2, 3, 4, 5), f.length, f.name, String(f));
console.log(new Function().toString(), new Function('/* cuerpo */').toString());
console.log(
  new Function('a //', 'return a')('comentario'),
  new Function('return this')() === globalThis,
  new Function('"use strict"; return this')(),
);
for (const args of [
  ['return', '}'], ['a b', ''], ['', '} {'], ['a', 'let a'], ['/*', '*/){'], ['', 'super.x'], ['', 'return await 1'],
  ['a = 1', '"use strict"'], ['a, a', '"use strict"'], ['a = super()', ''],
]) {
  try { console.log(typeof new Function(...args)); } catch (e) {
    console.log(JSON.stringify(args), e.name + ':', e.message);
  }
}
const GF = Object.getPrototypeOf(function* () { }).constructor, AF = Object.getPrototypeOf(async () => { }).constructor, AGF = Object.getPrototypeOf(async function* () { }).constructor;
console.log(GF.name, AF.name, AGF.name, [
  ...new GF('n', 'while (n--) yield n')(3),
], String(AF('return await 1')), String(new AGF('yield 1')));
AF('a', 'return await a')(7).then(v => console.log(v));
console.log(
  Function.prototype.constructor === Function,
  Function instanceof Function,
  Object.getPrototypeOf(Function) === Function.prototype,
  Function.prototype(),
  Function.length,
  Function.name,
  GF.length,
  Object.getPrototypeOf(GF) === Function,
);
class Sub extends Function { constructor() { super('return 42'); this.extra = 1; } }
const s = new Sub();
console.log(s(), s.extra, s instanceof Sub, s.name);
console.log(new Function({ toString: () => 'p' }, 'return p')(3), Function('return arguments.length')(1, 2));
