// Qué se evalúa antes y qué después al desestructurar: destino, clave, valor, valor por defecto y asignación.
const log = [];
const say = (name, value) => { log.push(name); return value; };
const flush = title => { console.log(title + ':', log.join(' ')); log.length = 0; };
const spy = (name, object) => new Proxy(object, {
  get(target, key) { say(`${name}.${String(key)}`); return Reflect.get(target, key); },
  set(target, key, value) { say(`${name}.${String(key)}=${value}`); return Reflect.set(target, key, value); },
  has(target, key) { say(`${String(key)}?${name}`); return Reflect.has(target, key); },
});
const target = spy('t', {}), source = spy('s', { a: 1, b: undefined, c: { d: 3 }, list: [1, 2] });

({ [say('k1', 'a')]: target[say('x1', 'p')], [say('k2', 'b')]: target[say('x2', 'q')] = say('def', 9) } = source);
flush('objeto');
({ a: say('o1', target).x, b: say('o2', target).y = say('def', 5), ...say('o3', target).rest } = { a: 1, z: 2 });
flush('con resto');
[
  say('o1', target).x,
  say('o2', target)[say('i', 0)] = say('def', 7),
  ...say('o3', target).more
] = new Set([1, undefined, 3, 4]);
flush('array');
({ c: { d: target.d }, list: [target.first, , target.third = say('def', 0)] } = source);
flush('anidado');
let w = { get v() { return say('w.v', target); } };
({ a: w.v.prop } = source);
flush('destino con getter');
w.v[say('clave', 'z')] = say('valor', 1);
flush('asignación corriente');

// Con variables, la clave se evalúa antes de mirar la propiedad y el valor por defecto solo si hace falta.
{
  const { [say('k1', 'a')]: one = say('no', 0), [say('k2', 'b')]: two = say('sí', 2), ...others } = source;
  flush('declaración');
  console.log(one, two, others);
}
((x = say('d1', 1), { a, b = say('d2', a) } = say('d3', { a: 5 }), [c = say('d4', x + a)] = []) => console.log(x, a, b, c))();
flush('parámetros');

// Las claves del resto: no se vuelven a leer las que ya se han nombrado, aunque fueran calculadas.
const sym = Symbol('s');
let n = 0;
const { [n++]: zero, [n++]: first, [sym]: symbolic, ...rest } = {
  0: 'cero', 1: 'uno', 2: 'dos', [sym]: 'sím', x: 'equis',
};
console.log(n, zero, first, symbolic, rest);
const key = { toString() { log.push('toString'); return 'x'; } };
const { [key]: viaKey, ...without } = { x: 1, y: 2 };
flush('clave convertida una vez');
console.log(viaKey, without);

// Intercambios.
let a = 1, b = 2, c = 3;
[a, b, c] = [c, a, b];
console.log(a, b, c);
const list = [1, 2, 3, 4];
[list[0], list[3]] = [list[3], list[0]];
[list[1], list[2]] = [list[2], list[1]];
console.log(list);
let i = 0;
const places = [];
[places[i++], places[i++], places[i++]] = 'xyz';
console.log(places, i);
let self = { value: 1 };
({ value: self.next, value: self } = self);
console.log(self);

// El valor de la expresión es lo que había a la derecha.
let q;
console.log(({ q } = { q: 1, r: 2 }), ([q] = 'hola'), (() => { let z; return ({ z } = 5); })());
