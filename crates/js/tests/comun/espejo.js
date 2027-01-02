// Recorre dos mundos a la vez, desde su objeto global, y dice en qué no son iguales: qué hay, en qué orden, con qué atributos y con qué enlaces. Devuelve
// cuántos objetos hay y las diferencias.
((left, right) => {
  const pairs = new Map([[left, right]]), known = new Set([right]), queue = [[left, right, 'ventana']], wrong = [];
  const note = (where, what) => { if (wrong.length < 20) wrong.push(`${where}: ${what}`); };
  const isObject = (x) => (typeof x === 'object' && x !== null) || typeof x === 'function';
  const show = (key) => (typeof key === 'symbol' ? `[${key.description}]` : key);
  const match = (a, b, where) => {
    if (!isObject(a) || !isObject(b)) {
      const isSame = typeof a === 'symbol' && typeof b === 'symbol' ? a.description === b.description : Object.is(a, b);
      if (!isSame) note(where, `${String(a)} y ${String(b)}`);
    } else if (pairs.has(a)) {
      if (pairs.get(a) !== b) note(where, 'lleva a otro sitio');
    } else if (a === b) note(where, 'es el mismo objeto');
    else if (known.has(b)) note(where, 'dos del primero son uno solo en el segundo');
    else { pairs.set(a, b); known.add(b); queue.push([a, b, where]); }
  };
  const contents = [[Map.prototype.entries, 'Map'], [Set.prototype.values, 'Set']];
  const inside = [Number.prototype.valueOf, String.prototype.valueOf, Boolean.prototype.valueOf, RegExp.prototype.toString];
  const ask = (work) => { try { return String(work()); } catch { return 'nada'; } };
  for (const [a, b, where] of queue) {
    if (typeof a !== typeof b) { note(where, `${typeof a} y ${typeof b}`); continue; }
    for (const test of [Object.isExtensible, Object.isSealed, Object.isFrozen, Array.isArray]) if (test(a) !== test(b)) note(where, test.name);
    if (typeof a === 'function' && Function.prototype.toString.call(a) !== Function.prototype.toString.call(b)) note(where, 'otra función');
    for (const get of inside) if (ask(() => get.call(a)) !== ask(() => get.call(b))) note(where, 'otro valor dentro');
    for (const [list, name] of contents) {
      let all, others;
      try { all = [...list.call(a)].flat(); } catch { all = null; }
      try { others = [...list.call(b)].flat(); } catch { others = null; }
      if (all?.length !== others?.length) note(where, `otro ${name}`); else all?.forEach((x, i) => match(x, others[i], `${where}<${i}>`));
    }
    match(Object.getPrototypeOf(a), Object.getPrototypeOf(b), `${where}.__proto__`);
    const keys = Reflect.ownKeys(a), others = Reflect.ownKeys(b);
    if (keys.length !== others.length) note(where, `${keys.length} claves y ${others.length}`);
    keys.forEach((key, i) => {
      const other = others[i], at = `${where}.${show(key)}`;
      if (typeof key !== typeof other || show(key) !== show(other)) { note(at, `en su sitio está ${other === undefined ? 'nada' : show(other)}`); return; }
      const mine = Reflect.getOwnPropertyDescriptor(a, key), theirs = Reflect.getOwnPropertyDescriptor(b, other);
      for (const name of ['writable', 'enumerable', 'configurable']) if (mine[name] !== theirs[name]) note(at, name);
      if ('value' in mine !== 'value' in theirs) { note(at, 'una se calcula y la otra no'); return; }
      for (const name of 'value' in mine ? ['value'] : ['get', 'set']) match(mine[name], theirs[name], name === 'value' ? at : `${at} (${name})`);
    });
  }
  return [pairs.size, wrong.join('\n')];
})
