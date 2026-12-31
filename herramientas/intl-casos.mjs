// Casos de prueba de `crates/intl` con la respuesta de Node, que lleva dentro V8 e ICU.
//
//   node herramientas/intl-casos.mjs CARPETA CUANTOS [SEMILLA] [familia…]
//
// Escribe un archivo por familia (`numeros.txt`, `fechas.txt`…). Los del repositorio se hacen con `… crates/intl/tests/datos 1`; para
// una tanda grande, otra carpeta y un número mayor, y luego `INTL_CASOS=CARPETA cargo test -p faro-intl --test node`.
//
// Un grupo empieza por `@orden<TAB>argumento…` y sigue con una línea por caso: `entrada<TAB>respuesta`. Lo leen las pruebas de
// `crates/intl/tests/node.rs`.
import { mkdirSync, writeFileSync } from 'node:fs';

const [, , carpeta, cuantos = '1', semilla = '2026', ...pedidas] = process.argv;
if (!carpeta) { console.error('uso: node herramientas/intl-casos.mjs CARPETA CUANTOS [SEMILLA] [familia…]'); process.exit(2); }
const N = Number(cuantos);

// ---- Azar reproducible -------------------------------------------------------------------------------------------------------

let estado = 0n;
const sembrar = (texto) => { estado = 0xcbf29ce484222325n; for (const c of texto) estado = BigInt.asUintN(64, (estado ^ BigInt(c.codePointAt(0))) * 0x100000001b3n); };
const azar = () => {
  estado = BigInt.asUintN(64, estado + 0x9e3779b97f4a7c15n);
  let z = estado;
  z = BigInt.asUintN(64, (z ^ (z >> 30n)) * 0xbf58476d1ce4e5b9n);
  z = BigInt.asUintN(64, (z ^ (z >> 27n)) * 0x94d049bb133111ebn);
  return Number((z ^ (z >> 31n)) >> 11n) / 2 ** 53;
};
const entero = (a, b) => a + Math.floor(azar() * (b - a + 1));
const uno = (lista) => lista[Math.floor(azar() * lista.length)];
const quiza = (p) => azar() < p;
const varios = (lista, n) => Array.from({ length: n }, () => uno(lista));

// ---- De dónde se elige -------------------------------------------------------------------------------------------------------

const IDIOMAS = ['es', 'es-419', 'es-CO', 'es-MX', 'es-AR', 'es-CL', 'es-PE', 'es-US', 'es-ES', 'en', 'en-US', 'en-GB', 'en-CA', 'en-AU', 'en-IN', 'fr', 'fr-CA', 'fr-CH', 'de', 'de-AT', 'de-CH', 'pt', 'pt-BR', 'pt-PT', 'it'];
const ZONAS = Intl.supportedValuesOf('timeZone');
const RARAS = ['America/Santiago', 'America/Caracas', 'Pacific/Apia', 'Asia/Kolkata', 'Europe/Madrid', 'Australia/Lord_Howe', 'Africa/Casablanca', 'America/Bogota', 'Europe/Dublin', 'America/St_Johns', 'Asia/Tehran', 'America/Argentina/San_Luis', 'Pacific/Kwajalein', 'America/Juneau', 'Asia/Manila', 'Antarctica/Troll', 'Africa/Monrovia', 'Europe/London', 'America/Mexico_City', 'America/New_York', 'UTC', '+05:30', 'Asia/Pyongyang', 'Africa/Cairo', 'America/Sao_Paulo'];

const MONEDAS = Intl.supportedValuesOf('currency'), UNIDADES = Intl.supportedValuesOf('unit'), CIFRAS = Intl.supportedValuesOf('numberingSystem');
const CORRIENTES = ['USD', 'EUR', 'COP', 'MXN', 'GBP', 'JPY', 'CHF', 'BRL', 'ARS', 'CLP', 'PEN', 'KWD', 'XYZ', 'PTE', 'CRC', 'CZK', 'PLN', 'INR'];

/** Unas opciones de cifras al azar. A veces no son válidas, y el error también cuenta. */
function opcionesDeCifras() {
  const o = {};
  if (quiza(0.12)) o.minimumIntegerDigits = entero(1, 6);
  if (quiza(0.3)) o.maximumFractionDigits = entero(0, 6);
  if (quiza(0.2)) o.minimumFractionDigits = quiza(0.8) ? entero(0, o.maximumFractionDigits ?? 4) : entero(0, 8);
  if (quiza(0.15)) o.maximumSignificantDigits = entero(1, 8);
  if (quiza(0.1)) o.minimumSignificantDigits = entero(1, o.maximumSignificantDigits ?? 6);
  if (quiza(0.15)) o.roundingMode = uno(['ceil', 'floor', 'expand', 'trunc', 'halfCeil', 'halfFloor', 'halfExpand', 'halfTrunc', 'halfEven']);
  if (quiza(0.1)) o.roundingPriority = uno(['auto', 'morePrecision', 'lessPrecision']);
  if (quiza(0.1)) o.trailingZeroDisplay = uno(['auto', 'stripIfInteger']);
  if (quiza(0.07)) { o.roundingIncrement = uno([2, 5, 10, 20, 25, 50, 100, 250, 5000, 3]); if (quiza(0.8)) { o.maximumFractionDigits = o.minimumFractionDigits = entero(0, 4); delete o.maximumSignificantDigits; delete o.minimumSignificantDigits; delete o.roundingPriority; } }
  return o;
}
function opcionesDeNumero() {
  const o = {}, estilo = uno(['decimal', 'decimal', 'percent', 'currency', 'currency', 'currency', 'unit', 'unit']);
  if (estilo !== 'decimal' || quiza(0.2)) o.style = estilo;
  if (estilo === 'currency') {
    o.currency = quiza(0.75) ? uno(CORRIENTES) : uno(MONEDAS);
    if (quiza(0.6)) o.currencyDisplay = uno(['code', 'symbol', 'narrowSymbol', 'name']);
    if (quiza(0.3)) o.currencySign = 'accounting';
  }
  if (estilo === 'unit') {
    o.unit = quiza(0.6) ? uno(UNIDADES) : `${uno(UNIDADES)}-per-${uno(UNIDADES)}`;
    if (quiza(0.7)) o.unitDisplay = uno(['long', 'short', 'narrow']);
  }
  if (quiza(0.4)) o.notation = uno(['compact', 'compact', 'compact', 'scientific', 'engineering', 'standard']);
  if (o.notation === 'compact' && quiza(0.6)) o.compactDisplay = uno(['short', 'long']);
  if (quiza(0.2)) o.useGrouping = uno(['min2', 'auto', 'always', false]);
  if (quiza(0.3)) o.signDisplay = uno(['auto', 'never', 'always', 'exceptZero', 'negative']);
  if (quiza(0.08)) o.numberingSystem = uno(CIFRAS);
  if (quiza(0.4)) Object.assign(o, opcionesDeCifras());
  return o;
}
/** Un valor como texto: un número, `n` detrás si es un BigInt, o comillas si es una cadena. */
function valor() {
  const r = azar();
  if (r < 0.06) return uno(['0', '-0', '1', '-1', '1000', '1000000', '2000000', '0.5', '1.5', '2.5', '0.005', '1.005', '999999', '9999.5', '999.95', '0.99', '1000000000', '1e21', '1e-7', '5e-324', '1.7976931348623157e308']);
  if (r < 0.09) return uno(['NaN', 'Infinity', '-Infinity']);
  if (r < 0.14) return `${quiza(0.3) ? '-' : ''}${varios('0123456789', entero(1, 40)).join('')}`.replace(/^(-?)0+(?=\d)/, '$1') + 'n';
  if (r < 0.19) return JSON.stringify(uno(['', ' ', '-', '+']).trim() + varios('0123456789', entero(1, 30)).join('') + (quiza(0.7) ? '.' + varios('0123456789', entero(1, 25)).join('') : '') + (quiza(0.1) ? `e${entero(-30, 30)}` : ''));
  if (r < 0.35) return String(entero(-20, 20));
  if (r < 0.55) return String(entero(-1e5, 1e7) / 10 ** entero(0, 4));
  const x = azar() * 10 ** entero(-6, 18);
  return String((quiza(0.25) ? -1 : 1) * (quiza(0.3) ? Math.round(x) : Number(x.toPrecision(entero(1, 17)))));
}
const leido = (v) => (v.endsWith('n') ? BigInt(v.slice(0, -1)) : v[0] === '"' ? JSON.parse(v) : Number(v));
const enTrozos = (partes) => partes.map((p) => `${p.source ? `${p.source[0] === 's' ? (p.source === 'shared' ? 'c' : 's') : 'e'}/` : ''}${p.type}:${p.value}`).join('|');

/** Unas opciones de fecha al azar: por estilos o por campos sueltos. */
function opcionesDeFecha() {
  const o = { timeZone: quiza(0.4) ? 'UTC' : uno(ZONAS) }, letras = ['long', 'short', 'narrow'], cifras = ['numeric', '2-digit'];
  if (quiza(0.3)) {
    if (quiza(0.7)) o.dateStyle = uno(['full', 'long', 'medium', 'short']);
    if (!o.dateStyle || quiza(0.6)) o.timeStyle = uno(['full', 'long', 'medium', 'short']);
  } else {
    // O un puñado de campos corriente, o cualquiera.
    const campos = quiza(0.5) ? uno(['ymd', 'ym', 'md', 'wmd', 'wymd', 'hi', 'his', 'h', 'ymdhi', 'ymdhis', 'mdhi', 'wh', 'w', 'm', 'y', 'd']) : [...'wgymdphisfz'].filter(() => quiza(0.3)).join('');
    const pon = (c, clave, de) => { if (campos.includes(c)) o[clave] = uno(de); };
    pon('w', 'weekday', letras); pon('g', 'era', letras); pon('y', 'year', cifras); pon('m', 'month', [...letras, ...cifras]); pon('d', 'day', cifras);
    pon('p', 'dayPeriod', letras); pon('h', 'hour', cifras); pon('i', 'minute', cifras); pon('s', 'second', cifras); pon('f', 'fractionalSecondDigits', [1, 2, 3]);
    if (campos.includes('z') || quiza(0.08)) o.timeZoneName = uno(['long', 'short', 'shortOffset', 'longOffset', 'shortGeneric', 'longGeneric']);
  }
  if (quiza(0.15)) o.hour12 = quiza(0.5); else if (quiza(0.15)) o.hourCycle = uno(['h11', 'h12', 'h23', 'h24']);
  if (quiza(0.05)) o.numberingSystem = uno(CIFRAS);
  return o;
}
const instante = () => {
  const r = azar();
  if (r < 0.75) return entero(0, 2 ** 31) * 1000 + entero(0, 999);
  if (r < 0.85) return Date.UTC(entero(1990, 2030), entero(0, 11), entero(1, 28), uno([0, 12, 0, 12, 6, 18, 20]), uno([0, 0, 0, 30]), uno([0, 0, 0, 1]));
  return Math.round((azar() - 0.5) * 2 * 10 ** entero(12, 14.9));
};

const salida = new Map();
let familia;
const grupo = (...cabecera) => familia.push('@' + cabecera.map((x) => (typeof x === 'object' ? JSON.stringify(x) : String(x))).join('\t'));
const caso = (entrada, respuesta) => {
  const linea = `${entrada}\t${respuesta}`;
  if (/[\n\r]/.test(linea)) throw new Error(`un caso lleva un salto de línea: ${JSON.stringify(linea)}`);
  familia.push(linea);
};
/** El primer texto de una excepción, para comparar también los errores. */
const intenta = (f) => { try { return f(); } catch (e) { return `!${e.name}: ${e.message}`; } };

/** Segundos al este de Greenwich. `getTimezoneOffset` se come los segundos de las horas solares antiguas. */
const desplazamiento = (t) => {
  const d = new Date(t), u = new Date(0);
  u.setUTCFullYear(d.getFullYear(), d.getMonth(), d.getDate());
  u.setUTCHours(d.getHours(), d.getMinutes(), d.getSeconds(), d.getMilliseconds());
  return Number.isNaN(u.getTime()) ? 'fuera' : (u.getTime() - t) / 1000;
};

const familias = {
  /** Desplazamientos de todas las zonas en instantes de toda la historia, y de hora local a instante cerca de los cambios. */
  zona() {
    const antes = process.env.TZ;
    for (const z of [...RARAS.filter((x) => x.includes('/')), ...(N > 1 ? ZONAS : varios(ZONAS, 12))]) {
      process.env.TZ = z;
      const instantes = Array.from({ length: 12 * Math.min(N, 10) }, () => (quiza(0.7) ? entero(-2.8e12, 2.1e12) : entero(-8.63e15, 8.63e15)));
      grupo('offset', z);
      for (const t of instantes) caso(t, desplazamiento(t));
      grupo('local', z);
      // Se busca un cambio entre dos instantes y se pregunta por horas locales a su alrededor.
      for (let i = 0; i < 6 * Math.min(N, 10); i++) {
        let a = entero(-2.5e12, 2.1e12), b = a + 200 * 864e5;
        if (desplazamiento(a) !== desplazamiento(b)) while (b - a > 1) { const m = Math.floor((a + b) / 2); if (desplazamiento(m) === desplazamiento(a)) a = m; else b = m; }
        const local = Math.floor((b + desplazamiento(b) * 1000) / 6e4) * 6e4 + entero(-150, 150) * 6e4, d = new Date(local);
        const y = d.getUTCFullYear();
        caso(local, new Date(y, d.getUTCMonth(), d.getUTCDate(), d.getUTCHours(), d.getUTCMinutes(), d.getUTCSeconds(), d.getUTCMilliseconds()).getTime());
      }
    }
    if (antes === undefined) delete process.env.TZ; else process.env.TZ = antes;
  },
  /** `Date.parse` y las formas fijas de escribir una fecha. */
  texto() {
    process.env.TZ = 'America/Bogota';
    grupo('parse', 'America/Bogota');
    const fijos = ['Dec 25, 1995', '25 December 1995 13:30 GMT+2', '2024/1/5', 'Mon, 25 Dec 1995 13:30:00 GMT', 'Mon, 25 Dec 1995 13:30:00 +0430', 'Tue Mar 01 2022 GMT+0530 (IST)', '2024', '5', '', ' ', 'mañana', '12/25/1995', '25/12/1995', '1995-12-17T03:24:00', '1995-12-17T03:24:00.123456789Z', '1995-12-17 03:24', '1995-12-17T24:00', '1995-12-17T24:01', '1995-12-17T03:24:00+05:00', '1995-12-17T03:24:00+0500', '1995-12-17T03:24:00+05', '1995-12-17T3:24', '1995-2-7', '1995-02-31', '1995-13-01', '+012024-01-01', '-000000-01-01', '-000001-01-01', '+275760-09-13T00:00:00.000Z', '+275760-09-13T00:00:00.001Z', '-271821-04-20', '-271821-04-19T23:59:59.999Z', 'May 5', 'foo 5', 'foo5', '5 foo', '12:30', '1/2/3 4:5:6.7', '2024 (foo', '2024 (a (b) c) 3', '2024)', '(2024) 2023', 'Jan 1 2024 12 PM', 'Jan 1 2024 12:00 PM', 'Jan 1 2024 12:00 AM', 'Jan 1 2024 13:00 PM', 'Jan 1 2024 0:00 PM', 'Jan 1 2024 12::', 'Jan 1 2024 12:30::', 'Jan 1 2024 10:00 EST', 'Jan 1 2024 10:00 PDT', 'Jan 1 2024 10:00 CET', 'Jan 1 2024 10:00Z', 'Jan 1 2024 10:00-5', 'Jan 1 2024 10:00-05:30', 'Jan 1 2024 10:00 GMT-12345', 'January1 2024', '1January 2024', '1-Jan-2024', 'Jan-1-2024', '01.02.2024', '2024.01.02', '1 2 3 4', '49', '50', '99', '100', '1/1/49', '1/1/50', '32 Jan 5', 'Sept 5 2024', 'Mayo 5 2024', 'Thu Jan 01 1970 01:00:00 GMT+0100 (hora estándar de Europa central)', '2024-01-01T00:00:00Z ', ' 2024-01-01', '2024-01-01T00:00 (x)', '2024-01-01 00:00Z', '20240101', '2024-01', '2024-01-', '2024-', '12345-01-01', '2024-W01', '1e3', '1.5', '-1', '-5', '+5', '1 -5', '2024-01-01T00:00:00.', '2024-01-01T00:00:00.1', '2024-01-01T00:00:00.00012', '2024-1-1 1:2:3.0045', 'Jan 1 2024 1:2:3.4.5', 'Jan 1 2024 10:00:60', 'Jan 1 2024 24:00', 'Jan 1 2024 24:00:01', '\u00a02024\u00a0', '2024\u2003', 'ａ 2024', '00000002024', '1 1 000099', '2024-01-01T12:00:00+24:00', '2024-01-01T12:00:00-00:00', '12:00 1/1/2024', '1/1/2024 12:00 +5', '1/1/2024, 12:00:00 p. m.', '31/12/2023', 'T', 'T10:00', '2024-01-01T', 'Z', 'GMT', 'GMT 2024', '2024 GMT', '2024 GMT 5', '2024 UTC+', '2024 UTC+5:', '2024 UTC+5:3', '2024 UTC+5:61'];
    const piezas = ['Jan', 'december', 'Mon', ',', ' ', ' ', ' ', '-', '/', ':', ':', '.', '+', '(', ')', '2024', '1', '12', '31', '05', '2', '1995', '99', '00', 'AM', 'pm', 'GMT', 'Z', 'T', 'EST', 'foo', '+0530', '10:30', '10:30:15', '.123', '2024-01-05', 'T10:20', '24:00', '+123456', '\u00a0', 'é'];
    for (const s of fijos) caso(JSON.stringify(s), Date.parse(s));
    for (let i = 0; i < 300 * N; i++) { const s = varios(piezas, entero(1, 9)).join(''); if (quiza(0.4) || !Number.isNaN(Date.parse(s))) caso(JSON.stringify(s), Date.parse(s)); }
    for (const z of ['America/Bogota', 'Asia/Kolkata', 'Europe/Madrid', 'America/St_Johns', 'UTC']) {
      process.env.TZ = z;
      grupo('text', z);
      for (const t of [0, -1, 8.64e15, -8.64e15, -6.3e13, ...Array.from({ length: 5 * N }, () => (quiza(0.6) ? entero(-1e12, 2e12) : entero(-8.64e15, 8.64e15)))]) {
        const d = new Date(t);
        caso(t, [d.toString(), d.toDateString(), d.toTimeString(), d.toUTCString(), d.toISOString()].join('|'));
      }
    }
    process.env.TZ = 'America/Bogota';
  },
  /** `NumberFormat`: el texto, los trozos y las opciones que quedan. */
  numeros() {
    for (let i = 0; i < (N > 1 ? 1000 * N : 300); i++) {
      const l = uno(IDIOMAS), o = opcionesDeNumero(), f = intenta(() => new Intl.NumberFormat(l, o));
      grupo('number', l, o);
      if (typeof f === 'string') { caso('error', f); continue; }
      if (quiza(0.3)) caso('resolved', JSON.stringify(f.resolvedOptions()));
      const modo = azar();
      for (let k = 0; k < 6; k++) {
        const v = valor();
        if (modo < 0.55) caso(v, intenta(() => f.format(leido(v))));
        else if (modo < 0.75) caso(`parts ${v}`, intenta(() => enTrozos(f.formatToParts(leido(v)))));
        else {
          const w = quiza(0.3) ? v : quiza(0.3) ? String(Number(String(leido(v))) + azar() / 100) : valor();
          caso(`${modo < 0.9 ? 'range' : 'rangeparts'} ${v} ${w}`, intenta(() => (modo < 0.9 ? f.formatRange(leido(v), leido(w)) : enTrozos(f.formatRangeToParts(leido(v), leido(w))))));
        }
      }
    }
  },
  /** Todas las monedas y unidades en todos los idiomas, con un caso para cada forma. */
  nombres_de_numeros() {
    const monedas = N > 1 ? MONEDAS : varios(MONEDAS, 5), unidades = N > 1 ? UNIDADES : varios(UNIDADES, 5);
    for (const l of IDIOMAS) {
      for (const currencyDisplay of ['symbol', 'narrowSymbol', 'name']) for (const currency of monedas) {
        grupo('number', l, { style: 'currency', currency, currencyDisplay });
        const f = new Intl.NumberFormat(l, { style: 'currency', currency, currencyDisplay });
        for (const v of [1, 1234.5]) caso(v, f.format(v));
      }
      for (const unitDisplay of ['long', 'short', 'narrow']) for (const unit of [...unidades, ...varios(unidades, N > 1 ? 8 : 2).map((u) => `${u}-per-${uno(unidades)}`)]) {
        grupo('number', l, { style: 'unit', unit, unitDisplay });
        const f = new Intl.NumberFormat(l, { style: 'unit', unit, unitDisplay });
        for (const v of [1, 2]) caso(v, f.format(v));
      }
      for (const compactDisplay of ['short', 'long']) for (const extra of [{}, { style: 'currency', currency: 'EUR' }]) {
        const o = { notation: 'compact', compactDisplay, ...extra }, f = new Intl.NumberFormat(l, o);
        grupo('number', l, o);
        for (let e = 0; e < 17; e++) for (const m of [1, 2.34]) caso(m * 10 ** e, f.format(m * 10 ** e));
      }
    }
  },
  plurales() {
    for (const l of IDIOMAS) for (const type of ['cardinal', 'ordinal']) for (let i = 0; i < 2 * N; i++) {
      const o = { type, ...(quiza(0.3) ? opcionesDeCifras() : {}), ...(quiza(0.3) ? { notation: uno(['compact', 'scientific', 'engineering']) } : {}) };
      const p = intenta(() => new Intl.PluralRules(l, o));
      grupo('plural', l, o);
      if (typeof p === 'string') { caso('error', p); continue; }
      caso('categories', p.resolvedOptions().pluralCategories.join(','));
      for (let k = 0; k < 10; k++) { const v = quiza(0.5) ? String(entero(0, 130)) : quiza(0.3) ? String(entero(1, 9) * 10 ** entero(3, 12)) : valor(); if (!/["n]/.test(v)) caso(v, intenta(() => p.select(leido(v)))); }
      for (let k = 0; k < 3; k++) { const [v, w] = [String(entero(0, 12)), String(uno([1, 2, 1e6, 8, 11, 21]))]; caso(`${v} ${w}`, p.selectRange(leido(v), leido(w))); }
    }
  },
  /** `DateTimeFormat`: el texto, los trozos, los intervalos y las opciones que quedan. */
  fechas() {
    for (let i = 0; i < (N > 1 ? 1000 * N : 400); i++) {
      const l = uno(IDIOMAS), o = opcionesDeFecha(), f = intenta(() => new Intl.DateTimeFormat(l, o));
      grupo('date', l, o);
      if (typeof f === 'string') { caso('error', f); continue; }
      const { locale, calendar, numberingSystem, timeZone, ...r } = f.resolvedOptions();
      caso('resolved', JSON.stringify(r));
      const modo = azar();
      for (let k = 0; k < 5; k++) {
        const t = instante();
        if (modo < 0.55) caso(t, f.format(t));
        else if (modo < 0.65 && !(o.era && /^(de|pt)/.test(l))) caso(`parts ${t}`, enTrozos(f.formatToParts(t)));
        else {
          const u = t + uno([0, 1, 999, 1e4, 6e5, 36e5, 5 * 36e5, 864e5, 3 * 864e5, 40 * 864e5, 400 * 864e5, 1e14, -1e14, -5e7]) * uno([1, 1, 1.3]);
          if (!(Math.abs(u) <= 8.64e15)) continue;
          // Unos patrones con era del alemán y el portugués llevan el año de la semana, y con él `formatRangeToParts` tumba este V8.
          if (modo >= 0.9 && /^(de|pt)/.test(l) && (o.era || Math.min(t, u) < -6e13)) continue;
          caso(`${modo < 0.9 ? 'range' : 'rangeparts'} ${t} ${Math.trunc(u)}`, modo < 0.9 ? f.formatRange(t, u) : enTrozos(f.formatRangeToParts(t, u)));
        }
      }
    }
  },
  /** `toLocaleString`, `toLocaleDateString` y `toLocaleTimeString`, que completan las opciones cada una a su manera. */
  metodos_de_fecha() {
    for (let i = 0; i < (N > 1 ? 200 * N : 100); i++) {
      const l = uno(IDIOMAS), o = quiza(0.4) ? { timeZone: uno(ZONAS), ...(quiza(0.4) ? { hourCycle: uno(['h11', 'h12', 'h23', 'h24']) } : {}) } : opcionesDeFecha();
      for (const m of ['toLocaleString', 'toLocaleDateString', 'toLocaleTimeString']) { grupo(m, l, o); const t = instante(); caso(t, intenta(() => new Date(t)[m](l, o))); }
    }
    for (const o of [{ timeZone: 'Foo/Bar' }, { timeZone: '' }, { timeZone: '+25:00' }, { timeZone: 'utc' }, { timeZone: '+05:30', timeZoneName: 'long' }, { calendar: 'x' }, { numberingSystem: 'a_b' }, { fractionalSecondDigits: 0 }, { fractionalSecondDigits: 3.9 }, { dateStyle: 'full', day: 'numeric' }, { dateStyle: 'full', era: 'short' }, { timeStyle: 'short', timeZoneName: 'short' }]) {
      for (const m of ['toLocaleString', 'toLocaleDateString', 'toLocaleTimeString']) { grupo(m, 'es', { timeZone: 'UTC', ...o }); caso(0, intenta(() => new Date(0)[m]('es', { timeZone: 'UTC', ...o }))); }
    }
  },
  /** Todas las combinaciones de campos corrientes en todos los idiomas. */
  patrones() {
    const anchos = { weekday: ['long', 'short'], era: ['short'], year: ['numeric', '2-digit'], month: ['numeric', '2-digit', 'long', 'short'], day: ['numeric', '2-digit'], hour: ['numeric', '2-digit'], minute: ['numeric'], second: ['numeric'], timeZoneName: ['short'] };
    for (const l of N > 1 ? IDIOMAS : IDIOMAS.slice(0, 12)) for (let i = 0; i < 12 * N; i++) {
      const o = { timeZone: 'UTC' };
      for (const [c, v] of Object.entries(anchos)) if (quiza(0.45)) o[c] = uno(v);
      const f = new Intl.DateTimeFormat(l, o);
      grupo('date', l, o);
      caso(1704467229045, f.format(1704467229045));
      for (const d of [6e4, 36e5, 864e5, 864e5 * 31, 864e5 * 366]) if (quiza(0.4)) caso(`range 1704467229045 ${1704467229045 + d}`, f.formatRange(1704467229045, 1704467229045 + d));
    }
  },
  relativos() {
    const unidades = ['second', 'minute', 'hour', 'day', 'week', 'month', 'quarter', 'year'];
    for (const l of IDIOMAS) for (const style of ['long', 'short', 'narrow']) for (const numeric of ['always', 'auto']) {
      const o = { style, numeric, ...(quiza(0.1) ? { numberingSystem: uno(CIFRAS) } : {}) }, f = new Intl.RelativeTimeFormat(l, o);
      grupo('relative', l, o);
      for (const u of N > 1 ? unidades : varios(unidades, 3)) {
        for (const v of [-2, -1, '-0', 0, 1, 2, ...Array.from({ length: Math.min(N, 4) }, () => entero(-9999999, 99999999) / 10 ** entero(0, 7))].slice(0, N > 1 ? 99 : 4)) caso(`${v} ${u}`, f.format(Number(v), u));
        const v = uno([1, -1, 0, 3, 1234.5]);
        caso(`parts ${v} ${u}`, enTrozos(f.formatToParts(v, u)));
      }
    }
  },
  listas() {
    const palabras = ['pan', 'Iñaki', 'hielo', 'hijo', 'ocho', 'hora', '11', '8', '111', 'yo', 'í', 'a|b', 'O', 'hiato', 'uva', ''].filter((p) => p !== 'a|b');
    for (const l of IDIOMAS) for (const type of ['conjunction', 'disjunction', 'unit']) for (const style of ['long', 'short', 'narrow']) {
      const o = { type, style }, f = new Intl.ListFormat(l, o);
      grupo('list', l, o);
      for (let k = 0; k < Math.min(5 * N, 30); k++) {
        const items = Array.from({ length: entero(0, 5) }, () => uno(palabras));
        caso(JSON.stringify(items), f.format(items));
        if (quiza(0.2)) caso(`parts ${JSON.stringify(items)}`, enTrozos(f.formatToParts(items)));
      }
    }
  },
  nombres() {
    const letras = [...'ABCDEFGHIJKLMNOPQRSTUVWXYZ'], regiones = letras.flatMap((a) => letras.map((b) => a + b)).concat(['001', '003', '005', '009', '019', '021', '150', '202', '419', '999', '840', 'us', '12', 'COL']);
    const lenguas = ['es', 'es-CO', 'es-419', 'en-GB', 'en-US', 'en-AU', 'zh-Hans', 'zh-Hant-TW', 'zh-TW', 'zh-HK', 'pt-BR', 'pt-PT', 'fr-CA', 'fr-CH', 'de-AT', 'de-CH', 'sr-Latn', 'de-1996', 'ca-valencia', 'en-u-nu-latn', 'und', 'und-CO', 'tlh', 'xx', 'sw-CD', 'nl-BE', 'ar-001', 'az-Arab', 'ES', 'es-latn', 'mo', 'sh', 'ro-MD', '', 'e', 'es_CO', 'es-CO-XX', 'cmn-Hans', 'iw', 'en-US-posix', 'de-foobar', 'ja', 'ko', 'ru', 'uk', 'hi', 'bn', 'pl', 'nl', 'sv', 'el', 'he', 'tr', 'vi', 'th', 'qu', 'ay', 'gn', 'nah', 'eu', 'gl', 'fil', 'yue', 'haw', 'chr', 'az', 'en-Latn-US', 'no'];
    const de = { region: regiones, language: lenguas, currency: [...MONEDAS, 'DEM', 'ESP', 'cop', 'XYZ', 'CO', ''], script: ['Latn', 'latn', 'Hans', 'Hant', 'Arab', 'Cyrl', 'Jpan', 'Hebr', 'Zzzz', 'Abcd', '', 'Lat'], calendar: [...Intl.supportedValuesOf('calendar'), 'GREGORY', 'x'], dateTimeField: ['era', 'year', 'quarter', 'month', 'weekOfYear', 'weekday', 'day', 'dayPeriod', 'hour', 'minute', 'second', 'timeZoneName', 'x'] };
    for (const l of IDIOMAS) for (const type in de) for (const style of N > 1 ? ['long', 'short', 'narrow'] : [uno(['long', 'short', 'narrow'])]) for (const languageDisplay of type === 'language' ? ['dialect', 'standard'] : ['dialect']) {
      const o = { type, style, languageDisplay }, con = new Intl.DisplayNames(l, o), sin = new Intl.DisplayNames(l, { ...o, fallback: 'none' });
      grupo('names', l, o);
      for (const c of N > 1 ? de[type] : varios(de[type], 7)) { caso(c, intenta(() => con.of(c))); if (quiza(0.2)) caso(`${c} none`, intenta(() => sin.of(c) ?? 'undefined')); }
    }
  },
  admitidos() {
    grupo('supported', '', '');
    for (const k of ['currency', 'numberingSystem', 'timeZone', 'unit', 'x', '']) caso(k, intenta(() => Intl.supportedValuesOf(k).join(' ')));
  },
  /** Etiquetas: la forma canónica, y cuáles se atienden y con qué extensiones. */
  etiquetas() {
    const lenguas = ['es', 'EN', 'fr', 'de', 'pt', 'it', 'ja', 'zh', 'iw', 'sh', 'sr', 'mo', 'cmn', 'und', 'tlh', 'x', 'abcd', 'no', 'art'], escrituras = ['Latn', 'cyrl', 'Hant', 'Qaai', 'zinh'], regiones = ['CO', 'us', '419', 'MX', 'SU', 'BU', 'CT', 'NT', 'PC', '840', 'GB', 'BE', 'XX', 'BR', '001', 'CA', 'AT', 'FM'];
    const variantes = ['valencia', '1996', 'posix', 'foobar', 'heploc', 'arevela', '1901', 'polytoni'], extensiones = ['u-nu-arab', 'u-nu-latn', 'u-nu-roman', 'u-hc-h23', 'u-hc-h12-nu-deva', 'u-ca-gregory', 'u-ca-buddhist', 'u-ca-islamicc', 'u-co-phonebk', 'u-kn-true', 'u-kn', 'u-foo-nu-thai', 'u-tz-uslax', 'u-tz-cnckg', 'x-priv', 'a-bbb-ccc', 't-es-latn-m0-true', 'u-nu-arab-nu-latn', 'u-rg-gbzzzz', 'u-sd-usca'];
    grupo('tag', '', '');
    for (let i = 0; i < 300 * N; i++) {
      const t = [uno(lenguas), quiza(0.25) && uno(escrituras), quiza(0.55) && uno(regiones), quiza(0.15) && uno(variantes), quiza(0.05) && uno(variantes), quiza(0.45) && uno(extensiones), quiza(0.08) && uno(extensiones)].filter(Boolean).join(quiza(0.98) ? '-' : '_');
      // De las lenguas que no tenemos solo se compara la forma canónica.
      if (!/^(es|en|fr|de|pt|it)\b/i.test(t)) { caso(`only ${t}`, intenta(() => Intl.getCanonicalLocales(t)[0])); continue; }
      caso(t, intenta(() => { const f = new Intl.DateTimeFormat(t, { hour: 'numeric' }).resolvedOptions(); return [Intl.getCanonicalLocales(t)[0], Intl.NumberFormat.supportedLocalesOf(t).length, new Intl.NumberFormat(t).resolvedOptions().locale, f.locale, f.numberingSystem, f.hourCycle].join(' '); }));
    }
  },
  /** Nombres de zonas. */
  nombres_de_zona() {
    const estilos = ['short', 'long', 'shortOffset', 'longOffset', 'shortGeneric', 'longGeneric'];
    for (const l of N > 1 ? IDIOMAS : ['es-CO', 'en', 'en-GB', 'fr', 'de', 'pt', 'it', 'es']) for (const e of estilos) {
      grupo('zone', l, e);
      for (const z of N > 1 ? [...ZONAS, ...RARAS, 'EST5EDT', 'Etc/GMT+5', 'GMT', 'Etc/Greenwich'] : [...varios(ZONAS, 6), ...varios(RARAS, 3)]) {
        const f = new Intl.DateTimeFormat(l, { timeZone: z, year: 'numeric', timeZoneName: e });
        for (const t of [1.7e12, ...Array.from({ length: Math.min(N, 3) }, () => entero(-1e12, 1.9e12))]) caso(`${z} ${t}`, f.formatToParts(t).find((p) => p.type === 'timeZoneName').value);
      }
    }
  },
};

// ---- Escritura ---------------------------------------------------------------------------------------------------------------

mkdirSync(carpeta, { recursive: true });
for (const [nombre, hacer] of Object.entries(familias)) {
  if (pedidas.length && !pedidas.includes(nombre)) continue;
  sembrar(`${semilla}/${nombre}`);
  salida.set(nombre, (familia = []));
  hacer();
  writeFileSync(`${carpeta}/${nombre}.txt`, familia.join('\n') + '\n');
  console.log(`${nombre}: ${familia.filter((l) => l[0] !== '@').length} casos, ${familia.join('\n').length} caracteres`);
}
