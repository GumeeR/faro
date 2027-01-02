// Lo que dice `stack` cuando por medio hay un getter, un setter, `call`, `apply` o una función atada.
const hot = (f, n = 400) => { let last; for (let i = 0; i < n; i++) last = f(i); return last; };
const trace = (f) => { try { return f(); } catch (e) { return e.stack; } };
const fail = (x) => { throw new Error('aquí'); };
class Caja {
  get x() { return fail(1); }
  set x(v) { fail(v); }
  static get s() { return fail(2); }
  get #p() { return fail(3); }
  privado() { return this.#p; }
  get y() { return this.x; }
  get nada() { return this.falta.algo; }
}
class Hija extends Caja { get x() { return super.x; } set x(v) { super.x = v; } }
const c = new Caja(), h = new Hija(), plain = { get x() { return fail(); }, get ['a' + 'b']() { return fail(); }, get [Symbol('sim')]() { return fail(); } }, given = Object.defineProperty({}, 'x', { get: function propio() { return fail(); }, set: (v) => fail(v) });
const read = (o) => o.x, write = (o, v) => { o.x = v; };
for (const o of [c, h, plain, given]) { console.log(hot(() => trace(() => read(o)))); console.log(hot(() => trace(() => write(o, 1)))); }
console.log(hot(() => trace(() => Caja.s)), hot(() => trace(() => c.privado())), hot(() => trace(() => c.y)), hot(() => trace(() => c.nada)), hot(() => trace(() => plain.ab)));
console.log(hot(() => trace(() => plain[Object.getOwnPropertySymbols(plain)[0]])), hot(() => trace(() => Reflect.get(c, 'x'))), hot(() => trace(() => read(new Proxy(c, {})))));
console.log(hot(() => trace(() => `${c.x}`)), hot(() => trace(() => { const { x } = c; return x; })), hot(() => trace(() => c.x++)), hot(() => trace(() => c?.x.y)));
function target(a) { return fail(a); }
const viaCall = () => target.call(c, 1), viaApply = () => target.apply(c, [1]), viaReflect = () => Reflect.apply(target, c, [1]), bound = target.bind(c, 1), viaBound = () => bound(), viaArguments = function () { return target.apply(this, arguments); }, viaRest = (...r) => target(...r), viaRestCall = (...r) => target.call(c, ...r), viaChain = () => target.call.call(target, c);
for (const f of [viaCall, viaApply, viaReflect, viaBound, viaArguments, viaRest, viaRestCall, viaChain]) console.log(hot(() => trace(() => f(1, 2))));
// Las que fallan ellas mismas.
const bad = { f: 1 }, wrong = { a: () => Function.prototype.call.call(1), b: () => Reflect.apply(1), c: () => target.apply(c, 1), d: () => bad.f.call(c), e: () => bad.f(...[1]), f: () => target(...1), g: (...r) => bad.f.apply(c, r), h: (...r) => bad.f(...r), i: function byArguments() { return bad.g.apply(c, arguments); }, j: () => Caja.call(c), k: () => Caja.bind(c)(), l: () => Caja.apply(c, [1]) };
for (const f of Object.values(wrong)) console.log(hot(() => trace(() => f(1))));
// La posición de cada llamada cuando hay varias en la línea, y quién es `this` en cada puesto.
const both = (o) => { return [1, () => 2].map((v) => v) && o.ok + o.x; }; console.log(hot(() => trace(() => both({ ok: 1, get x() { return fail(); } }))));
// Un getter con el nombre de otra propiedad, y una función que es a la vez método y getter.
const { get, set } = Object.getOwnPropertyDescriptor(Caja.prototype, 'x'), moved = Object.defineProperty({ m: target }, 'y', { get, set }), shared = Object.defineProperty({ m: target }, 'y', { get: target, set: target });
for (const f of [() => moved.y, () => { moved.y = 1; }, () => moved.m(), () => shared.y, () => { shared.y = 2; }, () => get.call({ m: get })]) console.log(hot(() => trace(f)).split('\n').slice(0, 3).join('\n'));
