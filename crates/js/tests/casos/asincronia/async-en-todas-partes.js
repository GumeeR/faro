// `await` dentro de cada construcción del lenguaje, con lo que se calcula antes y después.
const log = [];
const wait = (name, value = name) => {
  log.push('pide ' + name);
  return new Promise(resolve => setImmediate(() => { log.push('llega ' + name); resolve(value); }));
};
const flush = title => { console.log(title + ':', log.join(', ')); log.length = 0; };
const now = name => { log.push(name); return name; };
(async function () {
  console.log([now('a'), await wait('b'), now('c')], {
    [await wait('clave')]: now('v'), ...await wait('resto', { z: 1 }),
  });
  flush('literales');
  console.log(
    now('x') + await wait('y') + now('z'),
    `${now('p')}${await wait('q')}`,
    (await wait('f', (...args) => args))(now('1'), await wait('2')),
  );
  flush('operaciones');
  const o = { n: 1, get g() { now('lee g'); return { m: x => x }; } };
  o.n += await wait('5', 5);
  o[await wait('k')] = await wait('valor');
  o.g.m(await wait('arg'));
  let total = 10;
  const other = async () => { total = 100; };
  total += (await other(), 1);
  console.log(o.n, o.k, total);
  flush('asignaciones');
  const { a = await wait('defecto a'), b: [c = await wait('defecto c')] = [] } = { a: undefined };
  console.log(
    a,
    c,
    await wait('sí', true) ? await wait('rama') : await wait('no'),
    await wait('nulo', null) ?? await wait('otro'),
    (await wait('falso', 0)) && await wait('nunca'),
    (await wait('objeto', { deep: { x: 7 } }))?.deep.x,
  );
  flush('patrones y ramas');
  let rounds = 0;
  for (let i = await wait('inicio', 0); i < await wait('límite', 2); i += await wait('paso', 1)) rounds++;
  while (await wait('while', rounds-- > 0));
  do { rounds++; } while (await wait('do', rounds < 1));
  for (const x of [await wait('e1'), wait('e2')]) now(typeof x);
  for await (const x of [wait('f1'), 'f2', wait('f3')]) now('vuelta ' + x);
  for (const k in await wait('objeto', { k1: 1, k2: 2 })) now(k);
  flush('bucles');
  outer: for (const x of [1, 2, 3]) {
    for (const y of [1, 2]) { if (await wait('par', x === 2)) break outer; if (y === 1) continue outer; }
  }
  switch (await wait('caso', 2)) {
    case await wait('uno', 1): now('no');
    case await wait('dos', 2): now('sí'); await wait('dentro'); break;
    default: now('no');
  }
  flush('control');
  const order = await (async () => {
    try {
      try { throw await wait('error', new Error('E')); } catch (e) {
        now(await wait('en catch') + e.message);
        throw await wait('segundo', new Error('F'));
      } finally { now(await wait('en finally')); }
    } catch (e) { return await wait('devuelto', e.message); } finally { await wait('último'); }
  })();
  console.log(order);
  flush('try');
  class K { static x = 'fijo'; [await wait('método')]() { return 1; } static [await wait('campo')] = now('inicial'); }
  console.log(
    new K().método(),
    K.campo,
    new (await wait('K', K))() instanceof K,
    typeof await wait('typeof', 5),
    !await wait('no', false),
    -await wait('menos', 5),
    await await await wait('triple'),
  );
  flush('clases y unarios');
  const deep = async n => (n === 0 ? 0 : 1 + await deep(n - 1));
  console.log(await deep(300), await Promise.all([1, 2, 3].map(async x => {
    await null;
    return x * 2;
  })), (await wait('etiqueta', (s, v) => s.raw[0] + v))`t${await wait('v')}`);
  flush('final');
  void await wait('nada');
  (await wait('lista', [3, 1, 2])).sort();
  delete (await wait('borrar', o)).n;
  console.log('n' in o, await wait('en', 'k') in await wait('objeto', o), (await wait('izq', 1), await wait('der', 2)));
  flush('sueltos');
}).call({ yo: 1 });
