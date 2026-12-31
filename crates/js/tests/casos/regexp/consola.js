// Cómo las enseña la consola.
console.log(/a/g, [/a/, /b/i], { re: /[/]\/\n/u }, new Map([[/k/, /v/]]), new Set([/s/]));
console.log(Object.assign(/a/g, { x: 1, y: [1, 2] }), Object.assign(/a/, { [Symbol('s')]: 1 }));
console.log({ a: { b: { c: { d: 1 }, re: /x/, otra: Object.assign(/y/, { q: 1 }) } } }, { a: { b: { c: { re: Object.assign(/z/, { q: 1 }) } } } });
class Mia extends RegExp {}
class Rotulada extends RegExp { get [Symbol.toStringTag]() { return 'Rótulo'; } }
console.log(new Mia('a', 'g'), new Rotulada('b'), Object.assign(new Mia('c'), { x: 1 }), [new Mia('d')]);
console.log(Object.setPrototypeOf(/a/g, null), Object.assign(Object.setPrototypeOf(/a/g, null), { x: 1 }), Object.setPrototypeOf(/a/g, Array.prototype), Object.create(/a/g), Object.create(RegExp.prototype));
console.log(RegExp.prototype, RegExp, Object.getPrototypeOf('a'.matchAll('a')), 'a'.matchAll('a'), Mia);
const cambiada = /a/g; cambiada.toString = () => 'mía'; Object.defineProperty(cambiada, 'source', { value: 'otra' });
console.log(cambiada, [cambiada]);
console.log('%s %o %O %d %j', /a/g, /b/, /c/, /d/, /e/);
console.log(`${/a/g}`, /a/ + 'b', [/a/, /b/] + '', JSON.stringify({ a: /x/ }), Object.entries(/x/));
const ciclo = /c/; ciclo.yo = ciclo;
console.log(ciclo, /a/.exec('ba'), 'x'.match(/(?<n>x)/), 'aa'.match(/a/g));
console.log({ largo: 'x'.repeat(70), m: /(\w)(\w)/.exec('ab') });
console.log(new Proxy(/a/g, {}));
