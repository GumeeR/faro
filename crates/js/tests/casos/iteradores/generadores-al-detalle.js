// Lo que recibe y lo que devuelve un generador con next, return y throw en cada estado.
const show = result => JSON.stringify(result);
const step = (name, f) => { try { console.log(name, show(f())); } catch (e) { console.log(name, '!', String(e)); } };

function* talk() {
  console.log('  empieza');
  const a = yield 'uno';
  console.log('  recibe', a);
  try {
    const b = yield 'dos';
    console.log('  recibe', b);
  } catch (e) {
    console.log('  captura', String(e));
    yield 'desde catch';
  } finally {
    console.log('  finally');
    yield 'desde finally';
  }
  return 'fin';
}
let it = talk();
step('primer next', () => it.next('se pierde'));
step('segundo', () => it.next('A'));
step('throw', () => it.throw(new Error('mío')));
step('después', () => it.next());
step('termina', () => it.next());
step('ya terminado', () => it.next());
step('return terminado', () => it.return(7));
step('throw terminado', () => it.throw(new Error('tarde')));

it = talk();
step('return antes de empezar', () => it.return(5));
step('y next', () => it.next());
it = talk();
step('throw antes de empezar', () => it.throw(new Error('pronto')));
step('y next', () => it.next());
it = talk();
it.next();
it.next();
step('return con finally', () => it.return('pedido'));
step('sigue el finally', () => it.next());
step('acabado', () => it.next());

function* stubborn() { try { yield 1; } finally { return 'el finally manda'; } }
it = stubborn();
it.next();
step('finally que devuelve', () => it.return('pedido'));
it = stubborn();
it.next();
step('finally que devuelve, con throw', () => it.throw(new Error('se pierde')));
function* loop() { while (true) try { yield 1; } finally { continue; } }
it = loop();
it.next();
step('finally que continúa', () => it.return('pedido'));

function* itself() { try { it2.next(); } catch (e) { yield String(e); } }
const it2 = itself();
step('reentrar', () => it2.next());

// yield es una expresión: el orden importa.
function* order() { return [yield 'a', yield 'b', { x: yield 'c' }, `${yield 'd'}`, (yield 'e') ?? (yield 'f')]; }
it = order();
const seen = [];
for (let result = it.next(), n = 0; ; result = it.next(n === 5 ? null : n)) {
  seen.push(result.value);
  if (result.done) break;
  n++;
}
console.log(seen);

// Los argumentos y `this` se guardan aunque nadie empiece.
function* keeps(a, b = a * 2, ...rest) { yield [a, b, rest, this?.name, arguments.length]; a = 5; yield [a, arguments[0]]; }
it = keeps.call({ name: 'yo' }, 1, undefined, 3, 4);
console.log(it.next().value, it.next().value);
step('los parámetros se evalúan al llamar', () => (function* (a = (() => { throw new Error('ya'); })()) {})());
console.log(Object.prototype.toString.call(it), it[Symbol.iterator]() === it, typeof it.next, 'return' in it);
const protos = [keeps.prototype, Object.getPrototypeOf(it) === keeps.prototype, keeps.hasOwnProperty('prototype')];
console.log(protos[1], protos[2], Object.getOwnPropertyDescriptor(keeps, 'prototype').writable);
keeps.prototype = null;
console.log(Object.getPrototypeOf(keeps()) === Object.getPrototypeOf(function* () {}.prototype));
step('no se construye', () => new keeps());
