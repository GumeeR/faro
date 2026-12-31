prueba('async es un nombre corriente', () => {
  log(eval('var async = 1; async'), eval('var async = (x) => x * 2; async(4)'), eval('var async = 3; async\n5'), eval('({ async: 1 }).async'), eval('({ async() { return 7 } }).async()'));
});
prueba('flechas asíncronas y sus parecidos', () => {
  log([eval('async x => x'), eval('async (x) => x'), eval('async () => {}'), eval('(async) => 1'), eval('async => 1')].map((f) => f.constructor.name));
});
prueba('un salto detrás de async', () => {
  log(lanza(() => eval('var async = () => 0; async\n() => 1')), lanza(() => eval('var async; async\nx => x')), eval('var async = 1; async\nfunction af() {}\nasync'), typeof af);
});
prueba('un salto delante de la flecha', () => {
  log(lanza(() => eval('async ()\n=> 1')), lanza(() => eval('async x\n=> 1')), typeof eval('async (x) =>\n1'));
});
prueba('en métodos y propiedades', () => {
  const o = { async a() {}, async *b() {}, async 'c d'() {}, async 1() {}, async [`e`]() {}, async get() {}, async async() {} };
  log(Object.entries(o).map(([k, f]) => k + ' ' + f.constructor.name));
  for (const s of ['({ async\na() {} })', '({ async a: 1 })', '({ async a })', '({ async get x() {} })', '({ *async a() {} })', '({ async })', '({ get async() { return 1 } })', '({ async * a() {} })']) log(JSON.stringify(s), lanza(() => typeof eval('var async; ' + s)));
});
prueba('for (async of ...) está prohibido salvo entre paréntesis', () => {
  for (const s of ['for (async of []);', 'for ((async) of []);', 'for (async in {});', 'for (async of => {}; false;);', 'for (async.x of []);', 'for (let async of []);']) log(s, lanza(() => eval('var async = {}; ' + s)));
});
