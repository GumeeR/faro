// Llamar a lo que no se puede con apply, call, Reflect.apply y Reflect.construct.
const check = f => {
  const text = String(f).slice(6);
  try {
    console.log(text, '→', f());
  } catch (e) {
    console.log(text, '→', e.name + ':', e.message);
  }
};
let i = 0;
for (const v of [5, 'x', undefined, null, {}, [1], Symbol(), 5n, true, () => 1, class A { }, new Proxy({}, {})]) {
  t(++i, () => Reflect.apply(v, null, []));
  t(i, () => v(...[1], 2));
  t(i, () => Function.prototype.apply.call(v, null, []));
  t(i, () => Function.prototype.call.call(v));
  t(i, () => Reflect.construct(v, []));
  t(i, () => Reflect.construct(Object, [], v));
  t(i, () => new v(...[1], 2));
  t(i, () => Function.prototype.bind.call(v));
  t(i, () => Function.prototype.toString.call(v));
}
check(() => Reflect.apply(Math.max, null));
check(() => Reflect.apply(Math.max, null, 5));
check(() => Reflect.apply(Math.max, null, null));
check(() => Reflect.construct(Object, 5));
check(() => Math.max.apply(null, 5));
check(() => Math.max.apply(null, null));
check(() => Math.max.apply(null, { length: 2, 0: 1, 1: 5 }));
check(() => Math.max.apply(null, 'ab'));
