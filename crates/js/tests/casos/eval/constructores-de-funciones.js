// `new Function` y sus hermanas: el texto que se junta, el ámbito y los errores.
const t = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', `${e.name}: ${e.message}`); }
};
const AsyncFunction = (async () => { }).constructor, GeneratorFunction = (function* () { }).constructor, AsyncGeneratorFunction = (async function* () { }).constructor;
var scope = 'global';
t('básica', () => new Function('a', 'b', 'return a + b')(1, 2));
t('sin new', () => Function('return 5')());
t('sin nada', () => String(new Function()));
t('texto', () => String(new Function('a, b', 'c = 1', 'return a')));
t('parámetros en uno', () => new Function('a, b, ...c', 'return c.length')(1, 2, 3, 4));
t('no ve lo local', () => { const scope = 'local'; return new Function('return scope')(); });
t('this', () => new Function('return this === globalThis')());
t('estricta', () => new Function('"use strict"; return this')());
t('name y length', () => [new Function('a', 'b', '').name, new Function('a', 'b', '').length].join());
t('comentario en parámetros', () => new Function('a /* x */', 'b // y', 'return a + b')(1, 2));
t('cerrar antes', () => new Function('a) { return 1; } function g(', 'return 2'));
t('cuerpo con comentario al final', () => new Function('return 7 // fin')());
t('<!--', () => new Function('-->')() === undefined);
t('parámetro que no lo es', () => new Function('1', ''));
t('super', () => new Function('super.x'));
t('new.target', () => new (new Function('this.nt = new.target !== undefined'))().nt);
t('prototype', () => { const F = new Function('this.x = 1'); F.prototype.y = 2; return new F().y + new F().x; });
t('objetos como argumentos', () => new Function({ toString: () => 'a' }, { toString: () => 'return a * 2' })(4));
t('símbolo', () => new Function(Symbol()));
t('orden de conversión', () => {
  const log = [];
  new Function({ toString() { log.push(1); return 'a'; } }, { toString() { log.push(2); return ''; } });
  return log.join();
});
t('duplicados', () => new Function('a', 'a', 'return a')(1, 2));
t('duplicados en estricto', () => new Function('a', 'a', '"use strict"'));
t('use strict con parámetros raros', () => new Function('a = 1', '"use strict"'));
t('yield', () => new Function('var yield = 1; return yield')());
t('await', () => new Function('var await = 1; return await')());
t('generadora', () => [...new GeneratorFunction('n', 'while (n--) yield n')(3)].join());
t('generadora: texto', () => String(new GeneratorFunction('a', 'yield a')));
t('generadora: yield en parámetros', () => new GeneratorFunction('a = yield', ''));
t('asíncrona: texto', () => String(new AsyncFunction('await 1')));
t('asíncrona: await en parámetros', () => new AsyncFunction('a = await 1', ''));
t('generadora asíncrona: texto', () => String(new AsyncGeneratorFunction('yield await 1')));
t('constructores', () => [
  AsyncFunction.name,
  GeneratorFunction.name,
  AsyncGeneratorFunction.name,
  AsyncFunction.length,
  Object.getPrototypeOf(AsyncFunction) === Function,
].join());
t('no globales', () => [typeof globalThis.AsyncFunction, typeof globalThis.GeneratorFunction].join());
t('subclase', () => { class F extends Function { hi() { return 'hola ' + this(); } } return new F('return 1').hi(); });
t('prototipo de newTarget', () => { class F extends Function { } return new F('') instanceof F; });
new AsyncFunction('a', 'return await a * 2')(21).then(v => console.log('asíncrona', v));
(async () => {
  const out = [];
  for await (const x of new AsyncGeneratorFunction('yield 1; yield 2')()) out.push(x);
  console.log('generadora asíncrona', out.join());
})();
t('error dentro', () => { try { new Function('null.x')(); } catch (e) { return e.stack.split('\n')[1].trim(); } });
t('línea del error', () => {
  try { new Function('a', '\n\nthrow new Error("x")')(); } catch (e) { return e.stack.split('\n')[1].trim(); }
});
t('Function.prototype', () => [
  typeof Function.prototype, Function.prototype(), Function.prototype.name === '', Function.prototype.length,
].join());
t('new Function.prototype', () => new Function.prototype());
