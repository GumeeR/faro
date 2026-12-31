// Cómo se escribe en una traza un método con un nombre que no es un identificador.
const first = f => {
  try { f(); } catch (e) { const l = e.stack.split('\n')[1].trim(); console.log(l.slice(0, l.indexOf(' (/'))); }
};
for (const name of [
  'a-b', 'a.b', 'ñ', '1a', '$x', '_x', '7', 'a[b]', 'a<b>', 'if', '<x>', 'a b', 'Object.z', 'Objectx', 'get x',
  'set y', 'getx', 'á', '日本', 'a\u200c', '#x', '@', 'x#', 'a/b', 'async f', 'static', 'x.', '.x', 'a..b', 'x y.z',
]) {
  const o = { [name]() { throw new Error(); } };
  first(() => o[name]());
  const p = { q: o[name] };
  first(() => p.q());
}
class C {
  #p() { throw new Error(); }
  p() { this.#p(); }
  get #g() { throw new Error(); }
  g() { this.#g; }
  static #s() { throw new Error(); }
  static s() { C.#s(); }
}
first(() => new C().p());
first(() => new C().g());
first(() => C.s());
const f = function () { throw new Error(); };
for (const n of ['x-y', 'x.y', 'Foo.bar', 'C.m', 'ok', '']) {
  Object.defineProperty(f, 'name', { value: n });
  first(() => ({ f }).f());
  first(() => new C().constructor && f.call(new C()));
  C.prototype.zz = f;
  first(() => new C().zz());
}
