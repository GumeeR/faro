// Los métodos que cambian la fecha.
const orden = [];
const n = (nombre, valor = 1) => ({ valueOf() { orden.push(nombre); return valor; } });
const metodos = Object.getOwnPropertyNames(Date.prototype).filter((k) => k.startsWith('set'));
for (const m of metodos) {
  const ver = (que, ...resto) => console.log(m, que, ...resto, orden.splice(0).join());
  ver('no válida', new Date(NaN)[m](n('a'), n('b'), n('c'), n('d'), n('e')));
  ver('cero', new Date(0)[m](n('a'), n('b'), n('c'), n('d'), n('e')));
  ver('nada', new Date(0)[m](), new Date(0)[m](5, undefined), new Date(0)[m](undefined, 5), new Date(0)[m](null), new Date(0)[m]('7'));
  ver('lejos', new Date(1e12)[m](1e9), new Date(1e12)[m](-1e9), new Date(1e12)[m](1e300), new Date(1e12)[m](-Infinity), new Date(1e12)[m](2.9), new Date(1e12)[m](-2.9));
  // Convertir los argumentos puede cambiar la propia fecha: cuenta lo que valía antes.
  const cambia = new Date(0); ver('cambia', cambia[m]({ valueOf() { cambia.setTime(864e5 * 400); return 2; } }), cambia.getTime());
  const anula = new Date(0); ver('anula', anula[m]({ valueOf() { anula.setTime(NaN); return 2; } }), anula.getTime());
  const revive = new Date(NaN); ver('revive', revive[m]({ valueOf() { revive.setTime(0); return 2; } }), revive.getTime());
  const falla = new Date(0);
  try { falla[m](1, { valueOf() { throw new Error('a medias'); } }); } catch (e) { ver('falla', String(e), falla.getTime()); }
  try { new Date(0)[m](1n); } catch (e) { ver('bigint', String(e)); }
}

// Los meses cortos desbordan, y los años bisiestos.
const d = new Date(2024, 0, 31);
console.log(new Date(d.setMonth(1)).toISOString(), new Date(d.setFullYear(2023, 1, 29)).toISOString(), new Date(d.setDate(0)).toISOString());
const b = new Date(Date.UTC(2024, 1, 29));
console.log(new Date(b.setUTCFullYear(2023)).toISOString(), new Date(b.setUTCMonth(-13)).toISOString(), new Date(b.setUTCHours(-1)).toISOString(), new Date(b.setUTCHours(24, 60, 60, 1000)).toISOString());
for (const anio of [0, 1, 50, 99, 100, 99.9, -1, -0.5, NaN, 1970, '85']) console.log(anio, new Date(new Date(0).setYear(anio)).getFullYear(), new Date(new Date(0).setFullYear(anio)).getFullYear(), new Date(0).getYear());

// En una fecha congelada también: no es una propiedad.
const fija = Object.freeze(new Date(0));
console.log(fija.setTime(5), fija.getTime());
