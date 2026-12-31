// Qué hace JSON.stringify con lo que no es un objeto corriente.
const show = value => {
  try { console.log(JSON.stringify(value)); } catch (e) { console.log(e.name + ': ' + e.message); }
};
show(new Map([[1, 2]]));
show(new Set([1]));
show([new Number(3), new String('s'), new Boolean(false), Object(Symbol()), Object.assign(new String('s'), { x: 1 })]);
show(Object(1n));
show([NaN, Infinity, -0, 1e21, 1e-7, 0.1 + 0.2, 2 ** 53, -1e-320]);
show([undefined, () => 1, Symbol('x'), null]);
show({ a: undefined, b: () => 1, c: Symbol('x'), [Symbol('y')]: 1, d: null });
show(new Proxy({ a: 1, b: { c: 2 } }, {}));
show(new Proxy([1, [2]], {}));
show(new Proxy(() => 1, {}));
show(Object.create({ inherited: 1 }, {
  hidden: { value: 1 },
  own: { value: 2, enumerable: true },
  get: { get: () => 3, enumerable: true },
}));
show((function () { return arguments; })(1, 'a'));
show(new Error('no se ve'));
show(Object.assign([1, 2], { extra: 3 }));
show([, 1, , 2]);
show(new (class Point { #secret = 1; x = 1; static s = 2; get y() { return 2; } })());
show(globalThis.JSON);
show({ __proto__: { a: 1 }, b: 2 });
show({ ['__proto__']: 1 });
show(Object.create(null, { x: { value: [], enumerable: true } }));
show({ toJSON: 5, a: 1 });
show({ toJSON() { return undefined; } });
show([{ toJSON() { return undefined; } }, { toJSON() { return function () {}; } }]);
show({ a: { toJSON() { throw new RangeError('desde toJSON'); } } });
show({ get a() { throw new RangeError('desde el getter'); } });
Object.defineProperty(BigInt.prototype, 'toJSON', { value() { return this.toString() + 'n'; }, configurable: true });
show({ big: 5n, list: [2n ** 70n] });
delete BigInt.prototype.toJSON;
show({ big: 5n });
String.prototype.toJSON = function () { return typeof this + this.length; };
show(['abc', new String('de')]);
delete String.prototype.toJSON;

// Los que se contienen a sí mismos: el mensaje enseña el camino.
const direct = {}; direct.self = direct; show(direct);
const list = []; list[2] = list; show(list);
class Node { constructor(next) { this.next = next; } }
const ring = new Node(new Node({ items: [1, null] })); ring.next.next.items[1] = ring; show(ring);
const long = { a: { b: { c: { d: {} } } } }; long.a.b.c.d.back = long.a; show(long);
const anonymous = Object.create(null); anonymous.x = [anonymous]; show(anonymous);
const shared = { s: 1 }; show([shared, shared, { shared }]);

// Lo que hay que escapar.
show('"\\/\b\f\n\r\t\v\0\x1f\x7f\u2028\u2029\ud800\udc00é😀\udead');
show({ '"': 1, '\n': 2, 'á': 3, '\ud800': 4 });
console.log(JSON.stringify('\ud83d'), JSON.stringify('\ude00\ud83d'), JSON.stringify('a\ud83d\ude00b').length);
