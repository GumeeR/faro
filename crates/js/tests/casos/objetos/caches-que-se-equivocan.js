// Accesos repetidos desde el mismo sitio mientras cambian los objetos: lo recordado de la vez anterior no puede engañar.
const read = o => o.x, write = (o, v) => { o.x = v; }, call = o => o.m(), has = o => 'x' in o, len = o => o.length;
const twice = f => { f(); f(); return f(); };
const report = (name, ...values) => console.log(name, ...values);

{
  const proto = { x: 'proto' }, o = Object.create(proto);
  report(
    'tapar', twice(() => read(o)), o.x = 'propia', read(o), delete o.x, read(o), proto.x = 'otra', read(o),
    delete proto.x, read(o),
  );
  Object.prototype.x = 'de Object.prototype';
  report('desde arriba', read(o), read({}), read(5), read('s'), read([]), read(() => {}));
  delete Object.prototype.x;
  report('y quitada', read(o), read({}), read(5));
}
{
  const a = { x: 1 }, b = { x: 2 };
  twice(() => read(a));
  Object.defineProperty(a, 'x', { get: () => 'getter' });
  report('dato a getter', read(a), read(b));
  Object.defineProperty(b, 'x', { value: 3, writable: false });
  write(b, 9);
  report('solo lectura', read(b));
  const c = { x: 1 };
  twice(() => write(c, 2));
  Object.freeze(c);
  write(c, 5);
  report('congelado', read(c));
}
{
  class A { get x() { return 'A.x'; } m() { return 'A.m'; } }
  class B extends A {}
  const b = new B();
  report('heredado', twice(() => read(b)), twice(() => call(b)));
  B.prototype.m = () => 'B.m';
  report('método nuevo en medio', call(b));
  Object.defineProperty(B.prototype, 'x', { value: 'B.x', writable: true });
  report('dato que tapa a un getter', read(b));
  write(b, 'propia');
  report('y se escribe', read(b), Object.keys(b));
  Object.setPrototypeOf(b, { m: () => 'otro prototipo' });
  report('cambio de prototipo', call(b));
  Object.setPrototypeOf(B.prototype, null);
  const other = new B();
  report('prototipo sin padre', call(other), read(other), other.toString);
}
{
  const o = { m() { return 1; } };
  twice(() => call(o));
  o.m = function () { return this === o; };
  report('método cambiado', call(o));
  o.m = 5;
  try { call(o); } catch (e) { report('ya no es una función', e.message); }
}
{
  // Añadir desde el mismo sitio a objetos de la misma forma, con un setter que aparece en el prototipo.
  const log = [], make = () => { const o = {}; o.a = 1; write(o, 1); return o; };
  twice(make);
  Object.defineProperty(Object.prototype, 'x', { set(v) { log.push(v); }, configurable: true });
  const o = make();
  delete Object.prototype.x;
  report('setter que aparece', Object.keys(o), log, Object.keys(make()));
  Object.defineProperty(Object.prototype, 'x', { value: 0, writable: false, configurable: true });
  report('heredada de solo lectura', Object.keys(make()));
  delete Object.prototype.x;
  const closed = Object.preventExtensions({ a: 1 });
  write(closed, 1);
  report('no ampliable', Object.keys(closed));
}
{
  // Muchas formas distintas en el mismo sitio.
  const shapes = Array.from({ length: 40 }, (_, i) => ({ ['p' + i]: i, x: i }));
  let sum = 0;
  for (let round = 0; round < 3; round++) for (const s of shapes) { write(s, read(s) + 1); sum += read(s); }
  report('muchas formas', sum, shapes.filter(has).length);
  for (const s of shapes) delete s.x;
  report('y sin ella', shapes.filter(has).length, shapes.map(read).filter(v => v !== undefined).length);
}
{
  report('longitudes', [
    [1, 2], 'abc', { length: 9 }, () => {}, new String('xy'), Object.assign([], { length: 7 }), 5,
  ].map(len));
  const list = [1, 2, 3];
  twice(() => len(list));
  list.length = 1;
  report('array que encoge', len(list), (list[9] = 1, len(list)));
  String.prototype.x = 'texto';
  Number.prototype.x = 'número';
  report('primitivos', read('s'), read(1), read(true));
  delete String.prototype.x;
  report('primitivos después', read('s'), read(1));
  delete Number.prototype.x;
}
{
  // Los mismos nombres en otro orden, y borrar y volver a poner.
  const a = { x: 1, y: 2 }, b = { y: 2, x: 1 };
  report('otro orden', twice(() => read(a)), read(b), JSON.stringify(a), JSON.stringify(b));
  delete a.x;
  a.x = 3;
  report('borrar y poner', read(a), JSON.stringify(a), Object.keys({ ...b, x: 5 }));
  const proxy = new Proxy({ x: 'destino' }, { get: (t, k) => 'trampa ' + String(k) });
  report('mezclado con un proxy', [a, proxy, b, proxy].map(read));
}
