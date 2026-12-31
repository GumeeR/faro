// `apply` y `construct`.
const t = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', `${e.name}: ${e.message}`); }
};
const add = (a, b) => a + b;
const loud = new Proxy(add, { apply(target, self, args) { return `${self}|${args}|${target(...args)}`; } });
t('llamar', () => loud(1, 2));
t('call', () => loud.call('yo', 3, 4));
t('apply', () => loud.apply(null, [5, 6]));
t('Reflect.apply', () => Reflect.apply(loud, 7, [8, 9]));
t('como método', () => ({ m: loud, toString: () => 'obj' }).m(1, 1));
t('bind', () => loud.bind('ligado', 1)(2));
t('map', () => [1, 2].map(loud));
t('new de una flecha', () => new loud());
t('sin trampas', () => new Proxy(add, {})(2, 3));
t('typeof', () => typeof loud + typeof new Proxy(class { }, {}) + typeof new Proxy({}, {}));
t('name y length', () => [loud.name, loud.length].join());

class Point {
  constructor(x, y) { this.x = x; this.y = y; this.target = new.target.name; }
  norm() { return this.x + this.y; }
}
const Traced = new Proxy(Point, {
  construct(target, args, newTarget) {
    console.log('construct', target === Point, args, newTarget === Traced, newTarget.name);
    return Reflect.construct(target, args, newTarget);
  },
});
t('new', () => JSON.stringify(new Traced(1, 2)));
t('instanceof', () => new Traced(1, 2) instanceof Point);
t('norm', () => new Traced(3, 4).norm());
class Child extends Traced { constructor() { super(5, 6); this.z = 7; } }
t('super', () => JSON.stringify(new Child()));
t('Child instanceof', () => [new Child() instanceof Child, new Child() instanceof Point].join());
t('clase sin new', () => new Proxy(Point, {})());
t('construct a otro objeto', () => new (new Proxy(Point, { construct: () => ({ otro: 1 }) }))().otro);
t('Reflect.construct con newTarget', () => Reflect.construct(Point, [1, 2], new Proxy(class Raro { }, {})).target);
t('prototype desde la trampa get', () => {
  const NT = new Proxy(function () { }, { get(t, k) { console.log('get', String(k)); return Reflect.get(t, k); } });
  return Object.getPrototypeOf(Reflect.construct(Object, [], NT)) === NT.prototype;
});
t('un objeto no se puede llamar', () => new Proxy({}, { apply: () => 1 })());
t('apply hereda del manejador', () => new Proxy(add, Object.create({ apply: () => 'heredada' }))());
t('Function.prototype.toString', () => Function.prototype.toString.call(loud));
t('Object.prototype.toString', () => Object.prototype.toString.call(loud));
const nested = new Proxy(new Proxy(new Proxy(add, {}), {}), {});
t('anidados', () => nested(1, 2) + nested.length);
const async = new Proxy(async x => x, {});
async(1).then(v => console.log('asíncrona', v));
const gen = new Proxy(function* () { yield 1; }, {});
t('generadora', () => [...gen()]);
