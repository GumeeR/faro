// Escribe los datos de idiomas de `crates/intl/datos/` a partir de los de ICU que trae este Node.
//
//   node herramientas/intl-datos.mjs
//
// Un archivo por idioma, en texto, con secciones de líneas `clave<TAB>valor` ordenadas por bytes. Los campos de un valor se
// separan con `|`. Cada archivo guarda solo lo que cambia respecto a su padre (es-CO → es-419 → es → root), y quien lee recorre
// esa cadena. Los alias de ICU («el mes corto, si falta, es el largo») se resuelven aquí, para que el lector no los conozca.
import { readdirSync, unlinkSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { Icu } from './intl-icu.mjs';

const icu = new Icu();
const CARPETA = fileURLToPath(new URL('../crates/intl/datos/', import.meta.url));
const LENGUAS = ['de', 'en', 'es', 'fr', 'it', 'pt'];
const ANCHOS = { long: '', short: '-short', narrow: '-narrow' };
// Ninguno de estos idiomas tiene en CLDR textos para otras formas: «many» y las demás recurren a `other`.
const PLURALES = ['other', 'one'];
// Sin la medianoche: CLDR la nombra, pero ICU decidió no escribirla nunca, porque «12 de medianoche» no dice de qué día.
const PERIODOS = ['noon', 'morning1', 'morning2', 'afternoon1', 'afternoon2', 'evening1', 'evening2', 'night1', 'night2'];
const DIAS = [0, 1, 2, 3, 4, 5, 6], MESES = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];

// ---- Lectura con la herencia de ICU -----------------------------------------------------------------------------------------

const padre = (l) => {
  if (l === 'root') return null;
  const explicito = icu.leer(l)?.['%%Parent'];
  return explicito ?? (l.includes('_') ? l.slice(0, l.lastIndexOf('_')) : 'root');
};
const cadena = (l) => (l === null ? [] : [l, ...cadena(padre(l))]);

/** Lo que daría ICU para esa ruta: el primero de la cadena que la tenga; un alias vuelve a empezar desde el idioma pedido. */
function leer(l, carpeta, ruta) {
  for (const de of cadena(l)) {
    let v = icu.leer(carpeta + de);
    for (let i = 0; i < ruta.length && v !== undefined; i++) {
      v = v[ruta[i]];
      if (v?.alias !== undefined) {
        const destino = v.alias.split('/').slice(2);
        return leer(l, carpeta, [...destino, ...ruta.slice(i + 1)]);
      }
    }
    if (v !== undefined) return v;
  }
  return undefined;
}
/** Las claves que hay bajo una ruta en toda la cadena. */
function claves(l, carpeta, ruta) {
  const todas = new Set();
  for (const de of cadena(l)) {
    let v = icu.leer(carpeta + de);
    for (const k of ruta) v = v?.[k];
    if (v?.alias !== undefined) return claves(l, carpeta, [...v.alias.split('/').slice(2), ...ruta.slice(ruta.length)]);
    for (const k in v ?? {}) todas.add(k);
  }
  return [...todas];
}

const campo = (v) => {
  if (v === undefined || v === '∅∅∅') return '';
  if (typeof v !== 'string') throw new Error(`esperaba un texto: ${JSON.stringify(v)}`);
  if (/[|\t\n]/.test(v)) throw new Error(`un valor lleva un separador: ${v}`);
  return v;
};
const lista = (valores) => valores.map(campo).join('|').replace(/\|+$/, '');

/** Un texto por forma del plural, con `other` delante. La forma que repite `other` se deja vacía: es a la que se recurre. */
const plurales = (de) => { const [otro, ...resto] = PLURALES.map(de); return [otro, ...resto.map((x) => (x === otro ? '' : x))]; };

// ---- Qué se guarda de cada idioma --------------------------------------------------------------------------------------------

const unidades = Intl.supportedValuesOf('unit');
const tipoDeUnidad = new Map();
for (const [tipo, us] of Object.entries(icu.leer('unit/en').units)) for (const u in us) tipoDeUnidad.set(u, tipo);
// Los compuestos que ICU conoce de una pieza: «mph» no es «mi» + «/h».
const compuestas = [...tipoDeUnidad.keys()].filter((u) => {
  const [a, b, c] = u.split('-per-');
  return c === undefined && unidades.includes(a) && unidades.includes(b);
});
const sistemas = Object.entries(icu.leer('numberingSystems').numberingSystems).filter(([, s]) => !s.algorithmic && s.radix === 10);
const monedas = Object.keys(icu.leer('curr/en').Currencies);
// Los idiomas de dos letras y los que tienen datos en ICU: los demás casi no se nombran y ocupan la mitad de la tabla.
const CONOCIDAS = ['tlh', 'arn', 'nah', 'gsw', 'pap', 'sco', 'war', 'ilo', 'pam', 'min', 'ban', 'mad', 'tet', 'grc', 'ang', 'got', 'egy', 'akk', 'sux', 'syc', 'enm', 'fro', 'non', 'pro', 'wuu', 'hak', 'nan', 'tok', 'jbo', 'mul', 'zxx'];
const conDatos = new Set(icu.nombres().map((n) => n.match(/^([a-z]{3})\.res$/)?.[1]).filter(Boolean).concat(CONOCIDAS));
const escrituras = ['Arab', 'Armn', 'Beng', 'Cyrl', 'Deva', 'Ethi', 'Geor', 'Grek', 'Gujr', 'Guru', 'Hang', 'Hani', 'Hans', 'Hant', 'Hebr', 'Hira', 'Jpan', 'Kana', 'Khmr', 'Knda', 'Kore', 'Laoo', 'Latn', 'Mlym', 'Mong', 'Mymr', 'Orya', 'Sinh', 'Taml', 'Telu', 'Tfng', 'Thaa', 'Thai', 'Tibt', 'Zsye', 'Zsym', 'Zxxx', 'Zyyy', 'Zzzz', 'Brai', 'Latf', 'Copt', 'Egyp', 'Runr', 'Zmth'];
const enUso = new Set([...Intl.supportedValuesOf('currency'), 'DEM', 'ESP', 'FRF', 'ITL', 'PTE', 'ATS', 'HRK', 'BGN', 'VEF', 'XXX']);

function datosDe(l) {
  const s = {};
  const pon = (seccion, clave, valor) => { if (valor !== undefined && valor !== '') (s[seccion] ??= new Map()).set(clave, valor); };

  // Números. Lo que un sistema de cifras repite de `latn` se deja vacío, y lo que casi todos los demás comparten va en `*`:
  // quien lee busca el sistema, luego `*` y luego `latn`.
  const deCifras = (seccion, resto, valores) => {
    const comunes = valores('latn'), cuantos = new Map();
    pon(seccion, `latn${resto}`, lista(comunes));
    const suyos = sistemas.filter(([nu]) => nu !== 'latn').map(([nu]) => [nu, lista(valores(nu).map((v, i) => (v === comunes[i] ? '' : v)))]);
    for (const [, v] of suyos) cuantos.set(v, (cuantos.get(v) ?? 0) + 1);
    const [habitual, veces] = [...cuantos].sort((x, y) => y[1] - x[1])[0];
    if (veces > 40) pon(seccion, `*${resto}`, habitual);
    for (const [nu, v] of suyos) if (v !== habitual) { if (v === '') throw new Error(`${l} ${seccion} ${nu}: vacío y no habitual`); pon(seccion, nu + resto, v); }
  };
  const numeros = (nu, tabla, nombres) => nombres.map((k) => leer(l, '', ['NumberElements', nu, tabla, k]));
  deCifras('symbols', '', (nu) => numeros(nu, 'symbols', ['decimal', 'group', 'minusSign', 'plusSign', 'percentSign', 'exponential', 'infinity', 'nan', 'approximatelySign', 'currencyDecimal', 'currencyGroup']));
  deCifras('patterns', '', (nu) => numeros(nu, 'patterns', ['decimalFormat', 'percentFormat', 'currencyFormat', 'accountingFormat']));
  deCifras('range', '', (nu) => numeros(nu, 'miscPatterns', ['range']));
  // La notación compacta no depende del sistema de cifras. Van juntas las doce potencias, de mil a cien billones.
  for (const ancho of ['Short', 'Long']) for (const que of ['decimalFormat', 'currencyFormat']) {
    let previo = '';
    const potencias = Array.from({ length: 12 }, (_, i) => {
      const base = ['NumberElements', 'latn', `patterns${ancho}`, que, `1${'0'.repeat(i + 3)}`];
      const v = lista([...plurales((p) => leer(l, '', [...base, p])), leer(l, '', [...base, '1'])]);
      if (/[;=]/.test(v)) throw new Error(`un patrón compacto lleva un separador: ${v}`);
      // «00 mil» es «0 mil» con una cifra más: se escribe `=`.
      const igual = v !== '' && v === previo.replace('0', '00');
      previo = v;
      return igual ? '=' : v;
    });
    pon('compact', `${ancho.toLowerCase()}/${que.replace('Format', '')}`, potencias.join(';').replace(/^;+$/, ''));
  }
  pon('number', 'minimum-grouping', leer(l, '', ['NumberElements', 'minimumGroupingDigits']));

  // Monedas: símbolo, símbolo estrecho, nombre y nombre según el plural (vacío si es el mismo).
  for (const m of monedas) {
    const datos = leer(l, 'curr/', ['Currencies', m]);
    const estrecho = leer(l, 'curr/', ['Currencies%narrow', m]);
    const simbolo = datos?.[0] === m ? '' : datos?.[0];
    if (enUso.has(m)) {
      // `other` va siempre, y el nombre suelto, que suele ser el singular, se deja vacío si es el de `one`.
      const plural = plurales((p) => leer(l, 'curr/', ['CurrencyPlurals', m, p]));
      pon('currency', m, lista([simbolo, estrecho, datos?.[1] === (plural[1] || plural[0]) ? '' : datos?.[1], ...plural]));
    } else pon('currency', m, lista([simbolo, estrecho]));
    if (datos?.[2]) pon('currency-pattern', m, lista(datos[2]));
  }
  pon('number', 'currency-unit', lista(plurales((p) => leer(l, 'curr/', ['CurrencyUnitPatterns', p]))));

  // Lo que viene en tres anchos: el que repite el siguiente más ancho se deja vacío, y ahí mira quien lee.
  const porAnchos = (seccion, clave, valor) => {
    let ancho = '';
    for (const a of Object.keys(ANCHOS)) { const v = valor(ANCHOS[a]); pon(seccion, clave(a), v === ancho ? '' : v); ancho = v; }
  };

  // Unidades.
  const tabla = { '': 'units', '-short': 'unitsShort', '-narrow': 'unitsNarrow' };
  for (const u of [...unidades, ...compuestas]) porAnchos('unit', (a) => `${u}/${a}`, (sufijo) => {
    const base = [tabla[sufijo], tipoDeUnidad.get(u), u];
    return lista([leer(l, 'unit/', [...base, 'per']), ...plurales((p) => leer(l, 'unit/', [...base, p]))]);
  });
  porAnchos('unit', (a) => `per/${a}`, (sufijo) => leer(l, 'unit/', [tabla[sufijo], 'compound', 'per']));

  // Calendario gregoriano.
  const cal = (...r) => leer(l, '', ['calendar', 'gregorian', ...r]);
  const serie = (n, ...r) => { const v = cal(...r); return Array.isArray(v) ? v : n.map((i) => cal(...r, String(i))); };
  for (const ancho of ['wide', 'abbreviated', 'narrow']) {
    for (const uso of ['format', 'stand-alone']) {
      pon('calendar', `month/${uso}/${ancho}`, lista(serie(MESES, 'monthNames', uso, ancho)));
      pon('calendar', `day/${uso}/${ancho}`, lista(serie(DIAS, 'dayNames', uso, ancho)));
      pon('calendar', `period/${uso}/${ancho}`, lista(PERIODOS.map((p) => cal('dayPeriod', uso, ancho, p))));
    }
    pon('calendar', `era/${ancho}`, lista(serie([0, 1], 'eras', ancho)));
  }
  pon('calendar', 'ampm/wide', lista(serie([0, 1], 'AmPmMarkers')));
  pon('calendar', 'ampm/abbreviated', lista(serie([0, 1], 'AmPmMarkersAbbr')));
  pon('calendar', 'ampm/narrow', lista(serie([0, 1], 'AmPmMarkersNarrow')));
  pon('calendar', 'day-periods', periodosDelDia(l));
  const estilos = cal('DateTimePatterns'), conHora = cal('DateTimePatterns%atTime');
  pon('calendar', 'styles', lista(estilos));
  if (conHora) pon('calendar', 'at-time', lista(conHora));
  for (const k of claves(l, '', ['calendar', 'gregorian', 'appendItems'])) pon('append', k, cal('appendItems', k));
  for (const c of ['era', 'year', 'quarter', 'month', 'week', 'weekday', 'day', 'dayperiod', 'hour', 'minute', 'second', 'zone']) porAnchos('field', (a) => `${c}/${a}`, (sufijo) => leer(l, '', ['fields', c + sufijo, 'dn']));
  pon('interval', 'fallback', cal('intervalFormats', 'fallback'));
  for (const k of claves(l, '', ['calendar', 'gregorian', 'intervalFormats'])) {
    if (/[QwW]/.test(k) || k === 'fallback') continue;
    // Un patrón por cada campo en el que pueden diferir las dos fechas. El que repite el anterior se escribe `=`.
    let previo = '';
    pon('interval', k, lista(['G', 'y', 'M', 'd', 'B', 'a', 'h', 'H', 'm'].map((c) => {
      const patron = campo(cal('intervalFormats', k, c)), igual = patron !== '' && patron === previo;
      if (patron !== '') previo = patron;
      return igual ? '=' : sinRepetir(patron);
    })));
  }

  // Tiempo relativo.
  for (const u of ['second', 'minute', 'hour', 'day', 'week', 'month', 'quarter', 'year']) {
    for (const sentido of ['future', 'past']) porAnchos('relative', (a) => `${u}/${sentido}/${a}`, (sufijo) => lista(plurales((p) => leer(l, '', ['fields', u + sufijo, 'relativeTime', sentido, p]))));
    porAnchos('relative', (a) => `${u}/auto/${a}`, (sufijo) => lista([-2, -1, 0, 1, 2].map((d) => leer(l, '', ['fields', u + sufijo, 'relative', String(d)]))));
  }

  // Listas.
  for (const [nuestro, suyo] of [['conjunction', 'standard'], ['disjunction', 'or'], ['unit', 'unit']]) {
    porAnchos('list', (a) => `${nuestro}/${a}`, (sufijo) => lista(['2', 'start', 'middle', 'end'].map((p) => leer(l, '', ['listPattern', suyo + sufijo, p]))));
  }

  // Zonas horarias.
  const zonas = claves(l, 'zone/', ['zoneStrings']);
  for (const z of zonas) {
    const de = (k) => leer(l, 'zone/', ['zoneStrings', z, k]);
    const nombres = lista(['lg', 'ls', 'ld', 'sg', 'ss', 'sd'].map(de));
    const nombre = z.replace(/^meta:/, '').replaceAll(':', '/');
    if (z.startsWith('meta:')) pon('metazone', nombre, conHueco(nombres));
    else if (z.includes(':')) { pon('zone', nombre, nombres); pon('city', nombre, ciudad(nombre, campo(de('ec')))); }
    else if (typeof leer(l, 'zone/', ['zoneStrings', z]) === 'string') pon('zone-pattern', z, leer(l, 'zone/', ['zoneStrings', z]));
  }

  // Nombres.
  for (const [seccion, carpeta, tabla] of [['language', 'lang/', 'Languages'], ['language-short', 'lang/', 'Languages%short'], ['script', 'lang/', 'Scripts'], ['region', 'region/', 'Countries'], ['region-short', 'region/', 'Countries%short']]) {
    for (const k of claves(l, carpeta, [tabla])) if (seccion.startsWith('language') ? k.match(/^[a-z]{2}(_|$)/) || conDatos.has(k.slice(0, 3)) : !seccion.startsWith('script') || escrituras.includes(k)) pon(seccion, k.replaceAll('_', '-'), campo(leer(l, carpeta, [tabla, k])));
  }
  for (const k of Intl.supportedValuesOf('calendar')) pon('calendar-name', k, leer(l, 'lang/', ['Types', 'calendar', k === 'gregory' ? 'gregorian' : k === 'ethioaa' ? 'ethiopic-amete-alem' : k]));
  // Las variantes con nombre en todos los idiomas. Las demás solo lo tienen en inglés y casi nadie las usa.
  for (const k of ['1901', '1996', 'AREVELA', 'FONIPA', 'MONOTON', 'PINYIN', 'POLYTON', 'POSIX', 'REVISED', 'SCOTLAND', 'VALENCIA', 'WADEGILE']) pon('variant', k.toLowerCase(), leer(l, 'lang/', ['Variants', k]));
  for (const k of ['pattern', 'separator']) pon('name-pattern', k, leer(l, 'lang/', ['localeDisplayPattern', k]));
  return s;
}

/**
 * Los tres nombres largos de una zona casi solo cambian en medio: «hora de Chile», «hora estándar de Chile». Se escribe el
 * primero con lo que cambia entre dos `_`, y de los otros dos solo eso: `hora __de Chile|estándar |de verano `.
 */
function conHueco(nombres) {
  const [general, normal, verano, ...cortos] = nombres.split('|');
  if (!general || !normal || !verano) return nombres;
  if (nombres.includes('_')) throw new Error(`un nombre de zona lleva «_»: ${nombres}`);
  const tres = [general, normal, verano].map((x) => [...x]), corto = Math.min(...tres.map((x) => x.length));
  let antes = 0, despues = 0;
  while (antes < corto && tres.every((x) => x[antes] === tres[0][antes])) antes++;
  while (despues < corto - antes && tres.every((x) => x.at(-1 - despues) === tres[0].at(-1 - despues))) despues++;
  const medio = tres.map((x) => x.slice(antes, x.length - despues).join(''));
  const hueco = [`${tres[0].slice(0, antes).join('')}_${medio[0]}_${tres[0].slice(tres[0].length - despues).join('')}`, medio[1], medio[2], ...cortos].join('|');
  return hueco.length < nombres.length ? hueco : nombres;
}

/** La ciudad de una zona, salvo si es la que se lee en su propio nombre. */
const ciudad = (zona, nombre) => (nombre === zona.split('/').at(-1).replaceAll('_', ' ') ? '' : nombre);

/** Un rango suele repetir el mismo formato: «d MMM – d MMM y» se escribe `d MMM~ – ~ y` (lo repetido, lo de en medio, el resto). */
function sinRepetir(patron) {
  if (patron.includes('~')) throw new Error(`un rango lleva «~»: ${patron}`);
  let mejor = patron;
  for (let n = 1; 2 * n <= patron.length; n++) {
    const otra = patron.lastIndexOf(patron.slice(0, n));
    if (otra < n) continue;
    const corto = `${patron.slice(0, n)}~${patron.slice(n, otra)}~${patron.slice(otra + n)}`.replace(/~$/, '');
    if (corto.length < mejor.length) mejor = corto;
  }
  return mejor;
}

/**
 * Qué parte del día es cada hora, con una cifra por hora que dice la posición en la lista de nombres; y luego, si el mediodía en
 * punto tiene nombre propio en estas reglas.
 */
function periodosDelDia(l) {
  const { locales, rules } = icu.leer('dayPeriods'), reglas = rules[locales[cadena(l).find((x) => locales[x])]];
  const horas = Array(24).fill('');
  for (const [p, { from, before }] of Object.entries(reglas)) for (let h = parseInt(from); h < parseInt(before); h++) horas[h] = PERIODOS.indexOf(p);
  return horas.includes(-1) ? '' : lista([horas.join(''), reglas.noon ? 'x' : '']);
}

/** Los formatos sueltos se guardan tal como los declara cada idioma, aunque repitan el del padre: su orden decide los empates. */
function formatosSueltos(l) {
  const m = new Map();
  for (const [k, v] of Object.entries(icu.leer(l)?.calendar?.gregorian?.availableFormats ?? {})) if (typeof v === 'string' && !/[QwW]/.test(k)) m.set(k, campo(v));
  return m;
}

/** La región del idioma (la más probable, si no la dice) y el reloj que se usa en ella: `H` o `h`. */
function lugar(l) {
  const datos = icu.leer('supplementalData').timeData, { region } = new Intl.Locale(l.replaceAll('_', '-')).maximize();
  const { preferred } = datos[`${l.split('_')[0]}_${region}`] ?? datos[region] ?? datos['001'];
  // El plural de los cardinales es de cuatro clases, que aquí se llaman por la lengua que mejor las representa.
  const conjuntos = icu.leer('plurals').locales, conjunto = conjuntos[cadena(l).find((x) => conjuntos[x])];
  const plural = ['en', 'es', 'fr', 'it'].find((x) => conjuntos[x] === conjunto);
  if (!plural) throw new Error(`${l}: reglas del plural desconocidas`);
  // En qué día empieza la semana y cuántos días pide la primera del año: solo si algún formato lleva el año de la semana.
  const conSemanas = cadena(l).some((x) => [...formatosSueltos(x).values()].some((p) => p.replace(/'[^']*'/g, '').includes('Y')));
  const [primero, minimo] = icu.leer('supplementalData').weekData[region] ?? icu.leer('supplementalData').weekData['001'];
  return `[place]\nclock\t${preferred}\nplural\t${plural}\nregion\t${region}\n${conSemanas ? `week\t${primero}|${minimo}\n` : ''}`;
}

const ordenado = (m) => [...m].sort(([a], [b]) => (Buffer.compare(Buffer.from(a), Buffer.from(b))));

function archivo(l) {
  const mio = datosDe(l), suyo = l === 'root' ? {} : datosDe(padre(l)), partes = [];
  for (const [seccion, m] of Object.entries(mio)) {
    const cambia = ordenado(m).filter(([k, v]) => suyo[seccion]?.get(k) !== v);
    for (const k of suyo[seccion]?.keys() ?? []) if (!m.has(k)) cambia.push([k, '']);
    if (cambia.length) partes.push(`[${seccion}]\n${ordenado(new Map(cambia)).map(([k, v]) => `${k}\t${v}\n`).join('')}`);
  }
  const sueltos = formatosSueltos(l);
  if (sueltos.size) partes.push(`[available]\n${ordenado(sueltos).map(([k, v]) => `${k}\t${v}\n`).join('')}`);
  if (l !== 'root') partes.push(lugar(l));
  return partes.join('');
}

/** Lo que no depende del idioma: zonas horarias, decimales de las monedas, cifras y códigos que han cambiado de nombre. */
function mundo(idiomas) {
  const s = {}, pon = (seccion, clave, valor) => (s[seccion] ??= new Map()).set(clave, valor);
  const tipos = icu.leer('timezoneTypes'), info = icu.leer('zoneinfo64'), meta = icu.leer('metaZones');
  const region = new Map(info.Names.map((n, i) => [n, info.Regions[i]]));
  const minutos = (t) => (t.startsWith('9999') || t.startsWith('1970-01-01 00:00') ? '' : String(Date.parse(`${t.replace(' ', 'T')}Z`) / 60000));
  for (const con of Object.keys(tipos.typeMap.timezone)) {
    const id = con.replaceAll(':', '/');
    if (id === 'Etc/Unknown') continue;
    const usos = (meta.metazoneInfo[con] ?? []).map(([m, desde = '1970-01-01 00:00', hasta = '9999']) => `|${m},${minutos(desde)},${minutos(hasta)}`.replace(/,+$/, ''));
    pon('zone', id, (region.get(id) ?? '001') + usos.join(''));
  }
  for (const [con, a] of Object.entries(tipos.typeAlias.timezone)) pon('zone-alias', con.replaceAll(':', '/'), a);
  // Las abreviaturas de Java que ICU arrastra. Las de `SystemV/` no están en ningún sistema de hoy.
  for (const [i, n] of info.Names.entries()) if (!n.startsWith('SystemV/') && n !== 'Etc/Unknown' && !s.zone.has(n) && !s['zone-alias'].has(n)) {
    const destino = info.Names[info.Zones[i]];
    pon('zone-alias', n, tipos.typeAlias.timezone[destino.replaceAll('/', ':')] ?? destino);
  }
  // Las que se han quedado con la hora de verano para siempre. La IANA la llama ya hora estándar, pero ICU sigue diciendo «hora de
  // verano de Chile» en Punta Arenas, y eso no se puede saber por los archivos del sistema.
  for (const id of s.zone.keys()) {
    let z = info.Zones[info.Names.indexOf(id)];
    while (typeof z === 'number') z = info.Zones[z];
    if (!z?.trans || z.finalRule) continue;
    if (z.typeOffsets[2 * z.typeMap.at(-1) + 1] !== 0) pon('permanent-daylight', id, String(z.trans.at(-1)));
  }
  // La zona que representa a un uso horario en cada región. Casi siempre es la única que lo usa allí, y eso lo sabe ver quien
  // lee: solo se apunta cuando no basta. Un `-` quiere decir que hay una sola y aun así vale la del mundo.
  const deRegion = (m, r) => [...s.zone].filter(([, v]) => v.startsWith(`${r}|`) && v.split('|').slice(1).some((u) => u.split(',')[0] === m)).map(([id]) => id);
  for (const [m, zonas] of Object.entries(meta.mapTimezones)) {
    pon('metazone', m, zonas['001']);
    for (const r of new Set([...s.zone.values()].map((v) => v.split('|')[0]).concat(Object.keys(zonas)))) {
      const unica = deRegion(m, r), deducida = unica.length === 1 ? unica[0] : undefined;
      if (r !== '001' && zonas[r] !== deducida && !(zonas[r] === undefined && deducida === zonas['001'])) pon('metazone', `${m}/${r}`, zonas[r] ?? '-');
    }
  }
  for (const [r, z] of Object.entries(meta.primaryZones)) pon('primary-zone', r, z);
  const decimales = icu.leer('curr/supplementalData').CurrencyMeta;
  for (const m in decimales) if (decimales[m][0] !== decimales.DEFAULT[0]) pon('currency-digits', m, String(decimales[m][0]));
  for (const [nu, { desc }] of sistemas) {
    // El cero basta si las otras nueve cifras lo siguen en Unicode, que es casi siempre.
    const cifras = [...desc], seguidas = cifras.every((c, i) => c.codePointAt(0) === cifras[0].codePointAt(0) + i);
    pon('digits', nu, seguidas ? cifras[0] : desc);
  }
  // Las variantes que no se guardan, y a cuál de las que sí se parecen más.
  for (const n of icu.nombres()) {
    const l = n.match(/^([a-z]{2}_[A-Z0-9]{2,3})\.res$/)?.[1];
    if (l && LENGUAS.includes(l.slice(0, 2)) && !idiomas.includes(l)) pon('nearest-locale', l.replace('_', '-'), cadena(l).find((x) => idiomas.includes(x)).replace('_', '-'));
  }
  for (const [de, a] of Object.entries(tipos.bcpTypeAlias.tz)) pon('short-zone-alias', de, a);
  const alias = icu.leer('metadata').alias;
  for (const [nuestro, suyo] of [['language-alias', 'language'], ['script-alias', 'script'], ['region-alias', 'territory'], ['variant-alias', 'variant']]) {
    for (const [de, { replacement }] of Object.entries(alias[suyo])) if (!/^(i|no)_|_oed$/.test(de)) pon(nuestro, de.replaceAll('_', '-'), replacement.replaceAll('_', '-'));
  }
  return Object.entries(s).map(([seccion, m]) => `[${seccion}]\n${ordenado(m).map(([k, v]) => `${k}\t${v}\n`).join('')}`).join('');
}

// ---- Escritura ---------------------------------------------------------------------------------------------------------------

// Todas las variantes de ICU menos las del inglés de países donde casi nadie lo usa en la web.
const INGLES = ['001', '150', 'AU', 'CA', 'GB', 'HK', 'IE', 'IN', 'MT', 'NZ', 'PH', 'PK', 'NG', 'SG', 'US', 'ZA', 'JM', 'KE', 'GH', 'PR'];
const PEDIDOS = icu.nombres().map((n) => n.match(/^([a-z]{2}(_[A-Z0-9]+)?)\.res$/)?.[1])
  .filter((l) => l && LENGUAS.includes(l.slice(0, 2)) && (!l.startsWith('en_') || INGLES.includes(l.slice(3))));
const archivos = new Map([['world', mundo(PEDIDOS)], ...['root', ...PEDIDOS].map((l) => [l.replaceAll('_', '-'), archivo(l)])]);
for (const f of readdirSync(CARPETA)) if (f.endsWith('.txt')) unlinkSync(CARPETA + f);
let total = 0;
for (const [nombre, texto] of archivos) { writeFileSync(`${CARPETA}${nombre}.txt`, texto); total += Buffer.byteLength(texto); }
// La lista de archivos con su padre, para que el código no repita ninguna de las dos cosas.
const filas = ['root', ...PEDIDOS].map((l) => `    (${JSON.stringify(l.replaceAll('_', '-'))}, ${l === 'root' ? 'None' : `Some(${['root', ...PEDIDOS].indexOf(padre(l))})`}, include_str!("../../datos/${l.replaceAll('_', '-')}.txt")),`);
writeFileSync(fileURLToPath(new URL('../crates/intl/src/locale/files.rs', import.meta.url)), `//! Los archivos de datos y de quién hereda cada uno. Lo escribe \`herramientas/intl-datos.mjs\`.

/// Nombre, posición del padre en esta misma tabla y contenido.
#[rustfmt::skip]
pub(crate) const FILES: &[(&str, Option<usize>, &str)] = &[
${filas.join('\n')}
];

/// Lo que no depende del idioma.
pub(crate) const WORLD: &str = include_str!("../../datos/world.txt");
`);
console.log(`${archivos.size} archivos, ${total} bytes; ICU ${process.versions.icu}, CLDR ${process.versions.cldr}`);
