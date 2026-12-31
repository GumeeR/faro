// Errores dentro de una cadena con ?.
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
check(() => { (o?.p)(); });
check(() => { (o?.p).x(); });
check(() => { (o?.p)[n](); });
check(() => { ((o?.p) + 1)(); });
check(() => { (-o?.p)(); });
check(() => { [o?.p](); });
check(() => { [...o?.p]; });
check(() => { for (const x of o?.p); });
check(() => { const [a] = o?.p; });
check(() => { new (o?.p)(); });
check(() => { (o?.p)?.(); });
check(() => { (o?.p, n)(); });
check(() => { (o?.p || n)(); });
check(() => { o[o?.p](); });
check(() => { (o?.p)`x`; });
check(() => { (o?.q.r)(); });
check(() => { (o?.q).r(); });
check(() => { o?.q.r(); });
check(() => { o?.q?.r(); });
check(() => { o?.q.r.s(); });
check(() => { ([o.p] = [5])(); });
check(() => { ([, n = 1, ...u] = [5])(); });
check(() => { ({ p: n, q: { z: u } } = o)(); });
check(() => { ({ p: n, ...u } = o)(); });
check(() => { ([[n], { p: u }] = [[1], {}])(); });
check(() => { ({} = o)(); });
check(() => { ([] = [])(); });
check(() => { ({ [n]: u = 5 } = o)(); });
