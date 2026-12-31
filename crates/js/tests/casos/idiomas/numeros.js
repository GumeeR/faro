// `toLocaleString` de números, BigInt y arrays.
const probar = (f) => { try { console.log(String(f).slice(6), '→', f()); } catch (e) { console.log(String(f).slice(6), '→', String(e)); } };
const numeros = [0, -0, 1, -1, 12, 999, 1000, 1234, 9999, 12345, -12345.678, 0.1, 0.0005, 0.00049, 1.005, 2.5, 1e6, 1e21, 1.5e300, 5e-324, NaN, Infinity, -Infinity, Number.MAX_SAFE_INTEGER, 0.1 + 0.2];
for (const n of numeros) console.log(n, n.toLocaleString(), n.toLocaleString('es-ES'), n.toLocaleString('en'), n.toLocaleString('fr'), n.toLocaleString('de'), n.toLocaleString('es-MX'), new Number(n).toLocaleString('en-IN'));
for (const n of [0n, -5n, 1234n, 12345n, 123456789012345678901234567890n, -(10n ** 40n)]) console.log(n, n.toLocaleString(), n.toLocaleString('es'), n.toLocaleString('en'), Object(n).toLocaleString('en', { minimumFractionDigits: 2 }));

const opciones = [
  { style: 'currency', currency: 'COP' }, { style: 'currency', currency: 'eur' }, { style: 'currency', currency: 'USD', currencyDisplay: 'name' }, { style: 'currency', currency: 'JPY', currencyDisplay: 'code' },
  { style: 'percent' }, { style: 'percent', maximumFractionDigits: 1 }, { style: 'unit', unit: 'kilometer-per-hour' }, { style: 'unit', unit: 'liter', unitDisplay: 'long' },
  { minimumFractionDigits: 2 }, { maximumFractionDigits: 0 }, { minimumIntegerDigits: 8 }, { maximumSignificantDigits: 3 }, { minimumSignificantDigits: 9 }, { notation: 'compact' }, { notation: 'compact', compactDisplay: 'long' },
  { notation: 'scientific' }, { notation: 'engineering' }, { useGrouping: false }, { useGrouping: true }, { useGrouping: 'min2' }, { signDisplay: 'always' }, { signDisplay: 'exceptZero' }, { roundingMode: 'floor', maximumFractionDigits: 1 }, { roundingIncrement: 50, maximumFractionDigits: 2, minimumFractionDigits: 2 }, { trailingZeroDisplay: 'stripIfInteger', minimumFractionDigits: 2 }, { numberingSystem: 'arab' },
];
for (const o of opciones) console.log(o, [1234.567, -0.256, 98765432, 0].map((n) => ['es-CO', 'es', 'en'].map((i) => n.toLocaleString(i, o)).join(' ; ')).join(' | '));

for (const o of [{ style: 'currency' }, { style: 'a' }, { style: 'currency', currency: 'x' }, { style: 'unit' }, { style: 'unit', unit: 'legua' }, { useGrouping: 'a' }, { minimumFractionDigits: 200 }, { minimumFractionDigits: 'x' }, { minimumFractionDigits: 5, maximumFractionDigits: 2 }, { maximumSignificantDigits: 0 }, { roundingIncrement: 3 }, { notation: 'x' }, { numberingSystem: '?' }, null, 5, 'texto', { get style() { throw new Error('mío'); } }, { currency: Symbol('s') }, { minimumFractionDigits: 1n }])
  try { console.log(o === null || typeof o !== 'object' ? o : Object.keys(o).join(), (5).toLocaleString('es', o)); } catch (e) { console.log(Object.keys(Object(o)).join(), String(e)); }
for (const g of ['', 'true', 'false', true, false, 0, 1, null, undefined, 'always', 'auto', 'min2']) try { console.log(g, (1234).toLocaleString('es', { useGrouping: g }), (12345).toLocaleString('es', { useGrouping: g })); } catch (e) { console.log(g, String(e)); }
const leidas = [];
(5).toLocaleString('es', new Proxy({}, { get(_, k) { leidas.push(String(k)); } }));
console.log(leidas.join());
probar(() => Number.prototype.toLocaleString.call('a'));
probar(() => BigInt.prototype.toLocaleString.call(5));
probar(() => (5).toLocaleString('es-'));
probar(() => (5).toLocaleString(null));
probar(() => (5n).toLocaleString('es', { style: 'a' }));

// Los arrays pasan los argumentos a cada elemento.
const cuenta = { toLocaleString(...a) { return `${a.length}:${a.map((x) => typeof x)}`; } };
for (const args of [[], [undefined], ['es'], ['es', {}], [undefined, {}], ['es', undefined], [null], ['es', {}, 1]]) console.log(args, [cuenta, cuenta].toLocaleString(...args));
console.log([1234.5, [6789.1, null], undefined, 5n, 'a', true, {}].toLocaleString('de'), [].toLocaleString(), [,].toLocaleString());
const ciclo = [1.5]; ciclo.push(ciclo, 2.5); console.log(ciclo.toLocaleString());
for (let i = 0; i < 3; i++) console.log((1.5).toLocaleString('en'), (1.5).toLocaleString(), (1.5).toLocaleString('en', {}), (1.5).toLocaleString(['en']));
