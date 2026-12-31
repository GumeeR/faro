// De fecha a texto, con años de todas las clases.
const textos = ['toString', 'toDateString', 'toTimeString', 'toUTCString', 'toISOString', 'toJSON', 'toLocaleString', 'toLocaleDateString', 'toLocaleTimeString'];
const instantes = [0, -1, 1704456549078, 951782399999, 951782400000];
for (const anio of [-271820, -10000, -9999, -1000, -100, -1, 0, 1, 99, 100, 999, 1000, 1582, 1800, 1883, 1884, 1899, 1914, 1969, 1992, 1993, 2037, 2038, 9999, 10000, 275759]) {
  const d = new Date(0); d.setUTCFullYear(anio, 6, 4); d.setUTCHours(5, 6, 7, 8); instantes.push(+d);
}
instantes.push(8.64e15, -8.64e15);
for (const t of instantes) {
  const d = new Date(t);
  console.log(t);
  for (const m of textos) console.log('  ', m, d[m]());
  console.log('  ', d.getFullYear(), d.getMonth(), d.getDate(), d.getDay(), d.getHours(), d.getMinutes(), d.getSeconds(), d.getMilliseconds(), d.getYear(), d.getTimezoneOffset());
  console.log('  ', d.getUTCFullYear(), d.getUTCMonth(), d.getUTCDate(), d.getUTCDay(), d.getUTCHours(), d.getUTCMinutes(), d.getUTCSeconds(), d.getUTCMilliseconds());
}
const mala = new Date(NaN);
for (const m of Object.getOwnPropertyNames(Date.prototype)) {
  if (/^set|^constructor|Temporal/.test(m)) continue;
  try { console.log(m, mala[m]()); } catch (e) { console.log(m, String(e)); }
}

// `toJSON` vale para cualquier objeto.
const probar = (f) => { try { console.log(f()); } catch (e) { console.log(String(e)); } };
const json = Date.prototype.toJSON;
probar(() => json.call({ toISOString: 5 }));
probar(() => json.call({}));
probar(() => json.call(undefined));
probar(() => json.call(5));
probar(() => json.call({ valueOf: () => NaN, toISOString: () => 'no' }));
probar(() => json.call({ valueOf: () => Infinity, toISOString: () => 'no' }));
probar(() => json.call({ valueOf: () => 'NaN', toISOString: () => 'sí' }));
probar(() => json.call({ toISOString() { return [this === globalThis, arguments.length]; } }));
probar(() => JSON.stringify({ a: new Date(0), b: [new Date(NaN)], c: Object.assign(new Date(5), { toJSON: null }) }));

// `Symbol.toPrimitive`
const d = new Date(5), aTexto = Date.prototype[Symbol.toPrimitive];
probar(() => d + 1);
probar(() => d - 1);
probar(() => [d > 4, d == 5, d == String(d), +d, `${d}`, d * 2]);
for (const pista of ['number', 'string', 'default', 'Number', '', undefined, null, 5, {}, Symbol('s'), new String('number')]) probar(() => aTexto.call(d, pista));
probar(() => aTexto.call({ toString: () => 'texto', valueOf: () => 7 }, 'default'));
probar(() => aTexto.call({ toString: () => ({}), valueOf: () => 7 }, 'string'));
probar(() => aTexto.call({ toString: () => ({}), valueOf: () => ({}) }, 'number'));
probar(() => aTexto.call('x', 'number'));
