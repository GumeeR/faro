import * as ns from './exporta.mjs';
console.log(
  Reflect.ownKeys(ns),
  Object.getOwnPropertyDescriptor(ns, 'a'),
  ns[Symbol.toStringTag],
  Object.getOwnPropertyDescriptor(ns, Symbol.toStringTag),
);
console.log(
  'a' in ns, 'zzz' in ns, ns.zzz, Reflect.has(ns, 'default'), Reflect.get(ns, 'b'), Reflect.set(ns, 'a', 1),
  Reflect.deleteProperty(ns, 'a'), Reflect.deleteProperty(ns, 'zzz'), Reflect.isExtensible(ns),
  Reflect.preventExtensions(ns), Reflect.setPrototypeOf(ns, null), Reflect.setPrototypeOf(ns, {}),
);
console.log(Reflect.defineProperty(ns, 'a', { value: 1 }), Reflect.defineProperty(ns, 'a', { value: ns.a }), Reflect.defineProperty(ns, 'a', {
  value: ns.a, writable: true, enumerable: true, configurable: false,
}), Reflect.defineProperty(ns, 'a', { enumerable: false }), Reflect.defineProperty(ns, 'n', { value: 1 }));
for (const k in ns) console.log(k);
console.log({ ...ns }, Object.entries(ns), JSON.stringify(ns));
const { a, ...rest } = ns;
console.log(a, rest);
for (const f of [
  () => Object.freeze(ns),
  () => Object.seal(ns),
  () => Object.setPrototypeOf(ns, {}),
  () => Object.assign(ns, { a: 5 }),
  () => { ns.a = 1; },
  () => { delete ns.a; },
  () => ns(),
  () => new ns.b(),
  () => `${ns}`,
  () => ns.fn(),
  () => Object.create(ns).a,
  () => { Object.create(ns).a = 1; },
  () => { Object.create(ns).nueva = 1; },
]) try { console.log(f()); } catch (e) { console.log(e.name, e.message); }
