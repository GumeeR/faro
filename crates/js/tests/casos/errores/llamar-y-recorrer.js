// Recorrer lo que devuelve una llamada: el mensaje depende de la forma de la expresión.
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
check(() => { [...n()]; });
check(() => { [...o.p()]; });
check(() => { [...new n()]; });
check(() => { [...new o.p()]; });
check(() => { for (const x of n()); });
check(() => { for (const x of o.p()); });
check(() => { for (const x of new n()); });
check(() => { const [a] = n(); });
check(() => { const [a] = o.p(); });
check(() => { const [a] = new n(); });
check(() => { let a; [a] = n(); });
check(() => { let a; [a] = o.p(); });
check(() => { const { x: [a] = n() } = {}; });
check(() => { const { x: [a] = o.p() } = {}; });
check(() => { Math.max(...n()); });
check(() => { Math.max(...o.p()); });
check(() => { new Array(...n()); });
check(() => { [...n`x`]; });
check(() => { [...(n())]; });
check(() => { const [a] = (n()); });
check(() => { [...n()()]; });
check(() => { [...o.p().x]; });
check(() => { [...o.p().x()]; });
check(() => { [...o?.p()]; });
check(() => { [...n?.()]; });
check(() => { [...n() || 1]; });
check(() => { const { x } = n(); });
check(() => { const { x: [a] } = n(); });
check(() => { (([a] = n()) => 1)(); });
check(() => { for (const x of (n())); });
check(() => { for (const [x] of [n()]); });
check(() => { [...super_()]; });
check(() => { (function* () { yield* n(); })().next(); });
check(() => { (function* () { yield* o.p(); })().next(); });
check(() => { [...o.q.z.w()]; });
check(() => { [...o.q.z()]; });
check(() => { [...o['p']()]; });
check(() => { [...(() => 1)()()]; });
check(() => { const [a] = o.p.z(); });
check(() => { const [a = n()] = []; });
check(() => { const [[a] = n()] = []; });
check(() => { [...n(), ...o.p()]; });
check(() => { const [a] = [...n()]; });
check(() => { const [a] = [n()]; });
check(() => { var [a] = n(1, 2); });
check(() => { let [a] = n(...[1]); });
check(() => { [...n(...[1])]; });
check(() => { [...o.p(...[1])]; });
(async () => {
  for (const f of [
    async () => { for await (const x of n()); },
    async () => { for await (const x of o.p()); },
    async () => { for await (const x of new n()); },
    async () => { const [a] = await n(); },
    async () => { [...await n()]; },
  ]) try { await f(); } catch (e) { console.log(f.toString().slice(12), e.message); }
  for (const f of [
    async function* () { yield* n(); },
    async function* () { yield* o.p(); },
  ]) try { await f().next(); } catch (e) { console.log(f.toString().slice(12), e.message); }
})();
