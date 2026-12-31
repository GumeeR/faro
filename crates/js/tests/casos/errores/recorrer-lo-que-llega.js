// Errores al usar lo que devuelven yield y await.
function* g(k) {
  switch (k) {
    case 0: const [a] = yield 1;
    case 1: const [b, ...r] = yield 'dame';
    case 2: for (const x of yield 5);
    case 3: (yield 5)();
    case 4: (yield 5).x.y;
    case 5: [...(yield 1)];
    case 6: const { q } = yield 1;
  }
}
for (let k = 0; k < 7; k++) { const it = g(k); it.next(); try { it.next(); } catch (e) { console.log(k, e.message); } }
(async () => {
  for (const f of [
    async () => { const [a] = await 1; },
    async () => { (await 1)(); },
    async () => { for (const x of await 5); },
    async () => { const { a } = await null; },
    async () => { (await undefined).x; },
  ]) try { await f(); } catch (e) { console.log(e.message); }
})();
