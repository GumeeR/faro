// Recorrer propiedades y llamadas encadenadas.
const check = f => {
  const text = String(f).slice(6);
  try {
    console.log(text, '→', f());
  } catch (e) {
    console.log(text, '→', e.name + ':', e.message);
  }
};
const o = { p: 5, q: {} };
let n = 5, u;
const g = () => ({});
check(() => { [...g().x]; });
check(() => { [...g().x()]; });
check(() => { for (const x of g().x); });
check(() => { for (const x of g()); });
check(() => { for (const x of g(1).x.y); });
check(() => { const [a] = !g(); });
check(() => { [...g()[g()]]; });
check(() => { [...[g()].x]; });
check(() => { [...g() + g()]; });
check(() => { [...(g(), g().x)]; });
check(() => { [...new g().x]; });
check(() => { [...g`x`.x]; });
check(() => { const { ...x } = u; });
check(() => { const { ['name']: a } = u; });
check(() => { const { ['name']: a, b } = u; });
check(() => { const { [n]: a, b } = u; });
check(() => { const { [5]: a } = u; });
check(() => { const { 5: a } = u; });
check(() => { const { ['name']: a = 5 } = u; });
check(() => { const { ['name']: { a } } = o; });
check(() => { const { ['name']: { } } = o; });
check(() => { const { ['name']: [a] } = o; });
check(() => { ({ ['name']: n } = u); });
check(() => { ({ ['name']: n } = null); });
check(() => { const { x: { ['name']: a } } = o; });
check(() => { const { x: { ['name']: a } = 5 } = { x: null }; });
check(() => { const { [`name`]: a } = u; });
check(() => { const { a: { b } = n } = { a: null }; });
check(() => { const { ['a']: { b } = n } = { a: null }; });
check(() => { const { 2: { b } } = {}; });
check(() => { const { y: { b }, 2: c } = {}; });
check(() => { const { 2: b } = {}, { 2: { c } = {} } = u; });
