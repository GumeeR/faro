// Objetos con acceso por índice y por nombre, usados de todas las formas que admite el lenguaje. Se ejecuta en un navegador
// con los de verdad y en las pruebas con unos iguales hechos con la API de la crate. Espera cuatro variables:
//   list   NodeList de tres elementos: solo índices, de solo lectura
//   map    dataset con a=1, bC=2, toString=x: nombres que se escriben y se borran y que tapan al prototipo
//   coll   HTMLCollection de los mismos elementos, con los nombres `second`, `item` y `length`: índices y nombres ocultos
//   store  Storage vacío: nombres que se escriben y se borran y que no tapan al prototipo
(() => {
  const out = [];
  const show = v => typeof v === 'function' ? 'función' : typeof v === 'symbol' ? 'símbolo' : Array.isArray(v) ? `[${v.map(show)}]`
    : v && typeof v === 'object' ? v.id ? '#' + v.id : `{${Reflect.ownKeys(v).map(k => String(k) + ':' + show(v[k]))}}` : typeof v === 'string' ? `'${v}'` : String(v);
  const t = (name, f) => { let r; try { r = show(f()); } catch (e) { r = '! ' + e.name; } out.push(name + ' = ' + r); };
  const strict = (o, k, v) => { 'use strict'; o[k] = v; return 'escrito'; };
  const strictDelete = (o, k) => { 'use strict'; return delete o[k]; };
  const desc = (o, k) => { const d = Object.getOwnPropertyDescriptor(o, k); return d && [d.value, d.writable, d.enumerable, d.configurable, typeof d.get]; };
  const forIn = o => { const keys = []; for (const k in o) if (Object.hasOwn(o, k)) keys.push(k); return keys; };
  const every = (name, o, keys) => {
    for (const k of keys) {
      const label = `${name}.${String(k)}`;
      t(label, () => o[k]); t(label + ' in', () => k in o); t(label + ' propia', () => Object.hasOwn(o, k)); t(label + ' descriptor', () => desc(o, k));
      t(label + ' enumerable', () => Object.prototype.propertyIsEnumerable.call(o, k)); t(label + ' heredada', () => [Object.create(o)[k], k in Object.create(o)]);
    }
    t(name + ' keys', () => Object.keys(o)); t(name + ' for in', () => forIn(o)); t(name + ' entries', () => Object.entries(o)); t(name + ' copia', () => ({ ...o }));
    t(name + ' ownKeys', () => Reflect.ownKeys(o)); t(name + ' assign', () => Object.assign({}, o));
  };
  const writes = (name, o, keys) => {
    for (const k of keys) {
      const label = `${name}.${String(k)}`, after = () => [o[k], desc(o, k), Object.keys(o)];
      t(label + ' = 5', () => { o[k] = 5; return after(); }); t(label + ' = 6 estricto', () => strict(o, k, 6)); t(label + ' queda', after);
      t(label + ' Reflect.set', () => [Reflect.set(o, k, 7), o[k]]); t(label + ' define', () => [Reflect.defineProperty(o, k, { value: 8, writable: true, enumerable: true, configurable: true }), o[k]]);
      t(label + ' define solo valor', () => [Reflect.defineProperty(o, k, { value: 9 }), o[k]]); t(label + ' define get', () => [Reflect.defineProperty(o, k, { get: () => 1, configurable: true }), o[k]]); t(label + ' defineProperty', () => { Object.defineProperty(o, k, { value: 1 }); return 'bien'; });
      t(label + ' desde un hijo', () => { const child = Object.create(o); child[k] = 'hijo'; return [Object.hasOwn(child, k), child[k], o[k]]; }); t(label + ' otro receptor', () => { const other = {}; return [Reflect.set(o, k, 'otro', other), other[k], o[k]]; });
      t(label + ' delete', () => [delete o[k], o[k], k in o]); t(label + ' delete estricto', () => strictDelete(o, k)); t(label + ' al final', after);
    }
  };
  const integrity = (name, o) => {
    t(name + ' extensible', () => Object.isExtensible(o)); t(name + ' preventExtensions', () => { Object.preventExtensions(o); return 'bien'; }); t(name + ' Reflect.preventExtensions', () => Reflect.preventExtensions(o)); t(name + ' sigue extensible', () => Object.isExtensible(o));
    t(name + ' freeze', () => { Object.freeze(o); return 'bien'; }); t(name + ' isFrozen', () => [Object.isFrozen(o), Object.isSealed(o)]); t(name + ' seal', () => { Object.seal(o); return 'bien'; });
  };
  const symbol = Symbol('s');
  every('list', list, [0, 2, 3, '1', '01', -1, 1.5, 'length', 'item', 'zz', symbol, 4294967294, 4294967295]);
  t('list recorrer', () => [[...list].length, Array.from(list, x => x.id), Array.prototype.map.call(list, x => x.id), Array.prototype.indexOf.call(list, list[1]), Array.prototype.includes.call(list, undefined)]);
  writes('list', list, [0, 3, 'expando', symbol, '01']); every('list con más', list, [0, 'expando']);
  t('list concat', () => [].concat(list).length); t('list sort', () => Array.prototype.sort.call(list)); t('list push', () => Array.prototype.push.call(list, 1)); t('list reverse', () => Array.prototype.reverse.call(list)); t('list fill', () => Array.prototype.fill.call(list, 1)); t('list como prototipo', () => { const o = Object.setPrototypeOf({}, list); o[0] = 1; o[9] = 2; return [Object.keys(o), o[0], o[1]]; });
  every('map', map, ['a', 'bC', 'toString', 'nada', 'valueOf', 'constructor', '0', symbol]);
  writes('map', map, ['a', 'nueva', '0', 'valueOf', 'constructor', symbol]); t('map símbolo como valor', () => { map.s = Symbol(); return map.s; }); t('map valor que falla', () => { map.s = { toString() { throw new RangeError('x'); } }; }); t('map objeto', () => { map.o = { toString: () => 'texto' }; return map.o; }); t('map null', () => { map.n = null; map.u = undefined; return [map.n, map.u]; }); t('map +=', () => { map.n += 1; map.m ??= 'nuevo'; map.u &&= 'y'; return [map.n, map.m, map.u]; }); t('map borrar todas', () => { for (const k in map) delete map[k]; return Object.keys(map); });
  every('coll', coll, [0, 'second', 'item', 'length', 'nada', '1']); writes('coll', coll, ['second', 0, 'item', 'expando']); every('coll con más', coll, ['second', 'expando']);
  every('store', store, ['nada', 'getItem', 'length']); writes('store', store, ['clave', '7', 'getItem', symbol]); t('store orden', () => { store.b = 1; store.a = 2; store[1] = 3; store[0] = 4; return [Object.keys(store).sort(), store.a, store[1]]; }); t('store como prototipo', () => { const o = Object.create(store); o.b = 'mía'; return [Object.keys(o), store.b, o.b, o.a]; });
  for (const [name, o] of Object.entries({ list, map, coll, store })) integrity(name, o);
  t('JSON', () => JSON.stringify([map, store].map(o => Object.keys(o).sort()))); t('toString', () => [list, map, coll, store].map(o => Object.prototype.toString.call(o))); t('proxy', () => { const p = new Proxy(list, {}); return [p[0], Object.keys(p), 9 in p]; }); t('proxy de map', () => { const p = new Proxy(map, {}); p.z = 1; return [map.z, delete p.z, 'z' in map]; });
  return out.join('\n');
})();
