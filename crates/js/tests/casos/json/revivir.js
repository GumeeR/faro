// El segundo argumento de `JSON.parse`.
const t = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', `${e.name}: ${e.message}`); }
};
t('orden', () => {
  const log = [];
  JSON.parse('{"a":[1,{"b":2}],"c":3}', function (k, v) {
    log.push(k + '=' + JSON.stringify(v) + (Array.isArray(this) ? '[]' : '{}'));
    return v;
  });
  return log.join(' ');
});
t('doblar', () => JSON.stringify(JSON.parse('{"a":[1,2],"b":3}', (k, v) => (typeof v === 'number' ? v * 2 : v))));
t('borrar', () => JSON.stringify(JSON.parse('{"a":1,"b":2,"c":[1,2,3]}', (k, v) => (v === 2 ? undefined : v))));
t('la raíz', () => JSON.parse('5', (k, v) => [k, v])); t('raíz undefined', () => JSON.parse('{}', () => undefined));
t('que lanza', () => JSON.parse('[1]', () => { throw new RangeError('no'); }));
t('no es función', () => JSON.stringify([JSON.parse('[1]', 5), JSON.parse('[1]', null), JSON.parse('[1]', {})]));
t('añadir mientras se recorre', () => JSON.stringify(JSON.parse('{"a":1,"b":2}', function (k, v) {
  if (k === 'a') this.z = 9;
  return v;
})));
t('borrar lo que viene', () => {
  const log = [];
  JSON.parse('{"a":1,"b":2}', function (k, v) { log.push(k, v); if (k === 'a') delete this.b; return v; });
  return log.join();
});
t('cambiar lo que viene', () => JSON.stringify(JSON.parse('{"a":1,"b":{"c":2}}', function (k, v) {
  if (k === 'a') this.b = { d: 5, e: [6] };
  return typeof v === 'number' ? v + 1 : v;
})));
t('contexto', () => {
  const log = [];
  JSON.parse('{"a":1.50,"b":"\\u0041","c":[true,null,-0],"d":{},"e":12345678901234567890}', (k, v, c) => {
    log.push(k + ':' + JSON.stringify(c));
    return v;
  });
  return log.join(' ');
});
t('contexto de algo cambiado', () => {
  const log = [];
  JSON.parse('{"a":1,"b":2}', function (k, v, c) {
    if (k === 'a') this.b = 3;
    log.push(k + ':' + JSON.stringify(c));
    return v;
  });
  return log.join(' ');
});
t('números grandes', () => JSON.parse('{"n":9007199254740993}', (k, v, c) => (k === 'n' ? BigInt(c.source) : v)).n);
t('muchos', () => {
  let n = 0;
  JSON.parse(JSON.stringify(Array.from({ length: 5000 }, (_, i) => [i])), (k, v) => { n++; return v; });
  return n;
});
t('congelar', () => {
  'use strict';
  const o = JSON.parse('{"a":{"b":1}}', (k, v) => Object.freeze(v));
  return Object.isFrozen(o.a);
});
t('claves como texto', () => {
  const log = [];
  JSON.parse('[[1]]', (k) => { log.push(typeof k); });
  return log.join();
});
