// Desestructurar undefined, null y otras cosas que no se puede.
const check = f => {
  const text = String(f).slice(6);
  try {
    console.log(text, '→', f());
  } catch (e) {
    console.log(text, '→', e.name + ':', e.message);
  }
};
const o = { p: 5, q: {} };
let n = 5, a, b;
const k = 'k';
check(() => { (function ({ a } = null) { })(); });
check(() => { (function ({ a }) { })(null); });
check(() => { (function ({ a: { b } } = {}) { })(); });
check(() => { (function ({ a: { b } }) { })({}); });
check(() => { (function ({ a = 1 } = null) { })(); });
check(() => { (function ({ a: { b } = null }) { })({}); });
check(() => { (function ([{ b }]) { })([]); });
check(() => { (function ([{ b } = null]) { })([]); });
check(() => { (function ({ } = null) { })(); });
check(() => { (function ({ ...a } = null) { })(); });
check(() => { (function ({ [k]: a } = null) { })(); });
check(() => { const { p: { x: { y } } } = o; });
check(() => { const { z: { x } } = o; });
check(() => { const { z: { } } = o; });
check(() => { const { z: { ...a } } = o; });
check(() => { const { z: { [k]: a } } = o; });
check(() => { const { z: { x } = null } = o; });
check(() => { const { z: { x: { y } } } = o; });
check(() => { const { z: { x: [y] } } = o; });
check(() => { const { z: { x = 5 } } = o; });
check(() => { ({ z: { x: a } } = o); });
check(() => { ({ z: { x: a = 1 } } = o); });
check(() => { ({ z: { x: o.y } } = o); });
check(() => { ({ z: { } } = o); });
check(() => { [{ x: a }] = []; });
check(() => { [{ x: o.y }] = []; });
check(() => { [{}] = []; });
check(() => { for (const { a } of [null]); });
check(() => { for (const { a: { b } } of [{}]); });
check(() => { for (const [{ b }] of [[]]); });
check(() => { for ({ a } of [null]); });
check(() => { for ({ a: o.x } of [null]); });
check(() => { for ({ a: { b } } of [{}]); });
check(() => { try { throw null; } catch ({ a }) { } });
check(() => { try { throw {}; } catch ({ a: { b } }) { } });
check(() => { try { throw []; } catch ([{ b }]) { } });
check(() => { const { a: { b } } = o; });
check(() => { const { a: { 'x y': b } } = o; });
check(() => { const { a: { 5: b } } = o; });
check(() => { const { 5: { b } } = o; });
check(() => { const { z: a, y: { b } } = o; });
check(() => { const { q: { b: { a } } } = o; });
check(() => { const { q: { b: { a, c } } } = o; });
check(() => { const { z: { a: { b } = 5 } } = o; });
