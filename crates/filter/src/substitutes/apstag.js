// En lugar de `apstag.js` (Amazon Publisher Services). A cada subasta contesta enseguida que no hay pujas, y la web no se queda esperándolas.
(() => {
  'use strict';
  const waiting = self.apstag?._Q, call = (work, ...args) => { if (typeof work === 'function') setTimeout(() => work(...args), 0); };
  const apstag = (self.apstag = {
    ...self.apstag,
    init(config, done) { call(done); },
    fetchBids(config, done) { call(done, []); },
    setDisplayBids() {}, targetingKeys: () => [], renderImp() {}, debug() {},
    // Los datos de la persona: no se ha guardado ninguno.
    dpa(done) { call(done); }, rpa(tokens, done) { call(done); }, upa(tokens, done) { call(done); },
    _Q: [],
  });
  // Lo que pidió la página antes de que esto llegara: una letra y sus argumentos.
  const names = { i: 'init', f: 'fetchBids', di: 'dpa', ri: 'rpa', ui: 'upa' };
  for (const [what, args] of waiting ?? []) apstag[names[what]]?.(...args);
})();
