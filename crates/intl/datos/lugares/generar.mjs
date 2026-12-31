// Escribe `lugares.txt`, lo que necesita `Intl.Locale` de cada lengua y de cada país, preguntando a este Node.
//
//   node crates/intl/datos/lugares/generar.mjs
//
// El formato es el de los demás archivos de `datos/`: secciones de líneas `clave<TAB>valor` ordenadas por bytes. No está con ellos porque
// `herramientas/intl-datos.mjs` borra los suyos antes de escribirlos.
//
// Solo se guarda lo que no se deduce de lo demás:
//
//   [collation]  las ordenaciones de una lengua, si tiene alguna además de `emoji` y `eor`
//   [direction]  las escrituras que van de derecha a izquierda
//   [hours]      el reloj de una lengua en un país, si no es el del país
//   [likely]     la etiqueta más probable de una lengua, un país o una escritura, y las combinaciones que no salen de esas
//   [numbering]  el sistema de cifras de una lengua, o de una lengua en un país o con otra escritura, si no son las latinas
//   [region]     `reloj|primer día|fin de semana|calendarios`
import { writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const LETRAS = [...'abcdefghijklmnopqrstuvwxyz'];
const combinar = (n) => n === 0 ? [''] : combinar(n - 1).flatMap((t) => LETRAS.map((l) => t + l));
const locale = (t) => new Intl.Locale(t);
const probable = (t) => locale(t).maximize().toString();
/** Los códigos que Node sabe nombrar y que no son otra manera de escribir uno distinto. */
const conocidos = (type, codigos, campo) => {
  const nombres = new Intl.DisplayNames('en', { type, fallback: 'none' });
  return codigos.filter((c) => {
    try { return nombres.of(c) !== undefined && locale(campo === 'language' ? c : `und-${c}`)[campo] === c; } catch { return false; }
  });
};
const lenguas = conocidos('language', [...combinar(2), ...combinar(3)], 'language').filter((l) => l !== 'und');
const paises = conocidos('region', [...combinar(2).map((c) => c.toUpperCase()), ...Array.from({ length: 1000 }, (_, n) => String(n).padStart(3, '0'))], 'region').filter((r) => r !== 'ZZ');
const escrituras = conocidos('script', combinar(4).map((c) => c[0].toUpperCase() + c.slice(1)), 'script').filter((s) => s !== 'Zzzz');

const secciones = { collation: [], direction: [], hours: [], likely: [], numbering: [], region: [] };

// ---- Etiquetas probables. `predecir` hace lo mismo que `locale/places.rs`: se guarda lo que no acierta. -----------------------
const tabla = new Map();
const apuntar = (clave, valor) => { tabla.set(clave, valor); secciones.likely.push([clave, valor]); };
const partes = (t) => t.split('-');
const predecir = (lengua, escritura, pais) => {
  const exacta = tabla.get([lengua, escritura, pais].filter(Boolean).join('-'));
  if (exacta) return exacta;
  if (lengua !== 'und') {
    const base = tabla.get(lengua);
    if (!base) return [lengua, escritura, pais].filter(Boolean).join('-');
    const conPais = pais && !escritura && tabla.get(`${lengua}-${pais}`), conEscritura = escritura && !pais && tabla.get(`${lengua}-${escritura}`);
    const [, e, p] = partes(conPais || conEscritura || base);
    return `${lengua}-${escritura || e}-${pais || p}`;
  }
  const [l1, e1] = partes(tabla.get(`und-${pais}`) ?? tabla.get('und')), porEscritura = tabla.get(`und-${escritura}`);
  if (pais && (!escritura || escritura === e1 || !porEscritura)) return `${l1}-${escritura || e1}-${pais}`;
  if (!porEscritura) return `${l1}-${escritura || e1}-${partes(tabla.get('und'))[2]}`;
  const [l2, , p2] = partes(porEscritura);
  return `${l2}-${escritura}-${pais || p2}`;
};
const probar = (lengua, escritura, pais) => {
  const etiqueta = [lengua, escritura, pais].filter(Boolean).join('-'), real = probable(etiqueta);
  if (predecir(lengua, escritura, pais) !== real) apuntar(etiqueta, real);
};
apuntar('und', probable('und'));
for (const l of lenguas) if (probable(l) !== l) apuntar(l, probable(l));
for (const l of ['und', ...lenguas]) {
  for (const p of paises) probar(l, '', p);
  for (const e of escrituras) probar(l, e, '');
}
for (const e of escrituras) for (const p of paises) probar('und', e, p);

// ---- Lo demás ----------------------------------------------------------------------------------------------------------------
for (const l of lenguas) {
  const orden = locale(l).getCollations().join();
  if (orden !== 'emoji,eor') secciones.collation.push([l, orden]);
  const cifras = locale(l).getNumberingSystems().join();
  if (cifras !== 'latn') secciones.numbering.push([l, cifras]);
  for (const p of paises) {
    const alli = locale(`${l}-${p}`).getNumberingSystems().join();
    if (alli !== cifras) secciones.numbering.push([`${l}-${p}`, alli]);
  }
  // Con una escritura que no es la suya, lo normal es que sean las latinas.
  for (const e of escrituras) {
    const asi = locale(`${l}-${e}`).getNumberingSystems().join();
    if (asi !== (locale(l).maximize().script === e ? cifras : 'latn')) secciones.numbering.push([`${l}-${e}`, asi]);
  }
}
for (const e of escrituras) if (locale(`und-${e}`).getTextInfo().direction === 'rtl') secciones.direction.push([e, 'rtl']);
for (const p of paises) {
  // `xx` no es ninguna lengua: contesta lo del país.
  const l = locale(`xx-${p}`), reloj = l.getHourCycles().join(), { firstDay, weekend } = l.getWeekInfo();
  secciones.region.push([p, [reloj, firstDay, weekend.join(), l.getCalendars().join()].join('|')]);
  for (const lengua of lenguas.filter((c) => c.length === 2)) {
    const suyo = locale(`${lengua}-${p}`).getHourCycles().join();
    if (suyo !== reloj) secciones.hours.push([`${lengua}-${p}`, suyo]);
  }
}

const porClave = ([a], [b]) => (a < b ? -1 : a > b ? 1 : 0);
const texto = Object.entries(secciones).map(([nombre, filas]) => `[${nombre}]\n${filas.sort(porClave).map((f) => f.join('\t') + '\n').join('')}`).join('');
writeFileSync(fileURLToPath(new URL('lugares.txt', import.meta.url)), texto);
console.log(Object.entries(secciones).map(([n, f]) => `${n}: ${f.length}`).join(', '), `— ${Buffer.byteLength(texto)} bytes`);
