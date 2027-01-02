// Las claves de `indexedDB`: qué valores valen, en qué orden van y cómo se sacan de un objeto.
//
// Una clave se guarda como octetos hechos para que compararlos uno a uno dé el orden de la norma: número < fecha < texto < octetos < lista. Aquí son un
// texto en el que cada unidad es un octeto, así que se comparan con `<`. Ninguna es el principio de otra.
const { classOf } = faro, { publish, made, illegal, on } = faro.streams, { call } = Function.prototype;
/** Comprueba que hay bastantes argumentos, y da el principio de los demás errores. */
const need = (args, count, method, name) => { const what = on(method, name); faro.streams.need(args, count, what); return what; };
const NUMBER = '\x10', DATE = '\x20', TEXT = '\x30', BYTES = '\x40', LIST = '\x50', END = '\0', MAX_DEPTH = 2000;
const timeOf = call.bind(Date.prototype.getTime), { hasOwn } = Object, { isArray } = Array;
const isBinary = (x) => ArrayBuffer.isView(x) || classOf(x) === 'ArrayBuffer';
const isObject = (x) => x !== null && (typeof x === 'object' || typeof x === 'function');

/** Los octetos de una clave, o `null` si ese valor no puede serlo. */
const encode = (x, around = []) => {
  if (typeof x === 'number') return x === x ? NUMBER + faro.numberKey(x) : null;
  if (typeof x === 'string') return TEXT + faro.textKey(x);
  if (x === null || typeof x !== 'object') return null;
  if (isArray(x)) {
    if (around.length >= MAX_DEPTH || around.includes(x)) return null;
    around.push(x);
    let out = LIST;
    for (let i = 0, { length } = x; i < length; i++) {
      const key = hasOwn(x, i) ? encode(x[i], around) : null;
      if (key === null) return null;
      out += key;
    }
    around.pop();
    return out + END;
  }
  if (classOf(x) === 'Date') { const time = timeOf(x); return time === time ? DATE + faro.numberKey(time) : null; }
  if (!isBinary(x) || faro.streams.isDetached(ArrayBuffer.isView(x) ? x.buffer : x)) return null;
  return BYTES + faro.fromArray(x).replaceAll('\0', '\0\x01') + END + END;
};

/** El valor que hay en unos octetos. */
const decode = (key) => {
  let at = 0;
  const read = () => {
    const kind = key[at++];
    switch (kind) {
      case NUMBER: case DATE: { const n = faro.keyNumber(key, at); at += 8; return kind === DATE ? new Date(n) : n; }
      case TEXT: { const [text, end] = faro.keyText(key, at); at = end; return text; }
      case BYTES: {
        let end = at;
        while ((end = key.indexOf(END, end)) >= 0 && key[end + 1] !== END) end += 2;
        const bytes = key.slice(at, end).replaceAll('\0\x01', '\0');
        at = end + 2;
        return faro.toArray(bytes).buffer;
      }
      case LIST: { const out = []; while (at < key.length && key[at] !== END) out.push(read()); at++; return out; }
      default: return undefined;
    }
  };
  return read();
};
const compare = (a, b) => (a < b ? -1 : a > b ? 1 : 0);

const NOT_VALID = 'The parameter is not a valid key.';
/** Lo mismo, con el error de quien la pide. */
const keyOf = (x, what) => encode(x) ?? faro.fail('DataError', what + (isObject(x) && isBinary(x) ? `The ${ArrayBuffer.isView(x) ? 'viewed ' : ''}ArrayBuffer is detached.` : NOT_VALID));

// ---------------------------------------------------------------------- trozos

let limitsOf;
class IDBKeyRange {
  #limits;
  static { limitsOf = (x) => (isObject(x) && #limits in x ? x.#limits : null); }
  constructor(key, limits) { if (key !== made) throw new TypeError("Failed to construct 'IDBKeyRange': Illegal constructor"); this.#limits = limits; }
  get lower() { return view(this, 0); }
  get upper() { return view(this, 1); }
  get lowerOpen() { return (limitsOf(this) ?? illegal())[2]; }
  get upperOpen() { return (limitsOf(this) ?? illegal())[3]; }
  static only(value) { const what = need(arguments, 1, 'only', 'IDBKeyRange'), key = keyOf(value, what); return range(key, key, false, false); }
  static lowerBound(lower, open = false) { const what = need(arguments, 1, 'lowerBound', 'IDBKeyRange'); return range(keyOf(lower, what), undefined, !!open, true); }
  static upperBound(upper, open = false) { const what = need(arguments, 1, 'upperBound', 'IDBKeyRange'); return range(undefined, keyOf(upper, what), true, !!open); }
  static bound(lower, upper, lowerOpen = false, upperOpen = false) {
    const what = need(arguments, 2, 'bound', 'IDBKeyRange'), low = keyOf(lower, what), high = keyOf(upper, what);
    if (low > high) faro.fail('DataError', what + 'The lower key is greater than the upper key.');
    if (low === high && (lowerOpen || upperOpen)) faro.fail('DataError', what + 'The lower key and upper key are equal and one of the bounds is open.');
    return range(low, high, !!lowerOpen, !!upperOpen);
  }
  includes(value) {
    const [low, high, lowOpen, highOpen] = limitsOf(this) ?? illegal(), key = keyOf(value, need(arguments, 1, 'includes', 'IDBKeyRange'));
    return (low === undefined || key > low || (key === low && !lowOpen)) && (high === undefined || key < high || (key === high && !highOpen));
  }
}
const range = (...limits) => new IDBKeyRange(made, limits), ALL = [undefined, undefined, false, false];
// Cada extremo se convierte una vez: tiene que ser siempre el mismo objeto.
const shown = new WeakMap();
const view = (own, side) => {
  const key = (limitsOf(own) ?? illegal())[side];
  if (key === undefined) return undefined;
  let both = shown.get(own);
  if (!both) shown.set(own, (both = []));
  return (both[side] ??= [decode(key)])[0];
};
Object.defineProperty(IDBKeyRange, 'length', { value: 0, configurable: true });
publish(IDBKeyRange);

/** Los límites que pide un argumento: una clave, un trozo o, si `isOptional`, nada. */
const limits = (query, what, isOptional) => {
  const own = limitsOf(query);
  if (own) return own;
  if (query === undefined || query === null) return isOptional ? ALL : faro.fail('DataError', what + 'No key or key range specified.');
  const key = keyOf(query, what);
  return [key, key, false, false];
};

// ---------------------------------------------------------------------- rutas

// Casi todas son de letras corrientes. Lo demás es caro de preparar, y no se hace hasta que hace falta.
let anyName;
const isName = (name) => /^[\w$]+$/.test(name) ? !(name[0] >= '0' && name[0] <= '9') : (anyName ??= /^[\p{ID_Start}$_][\p{ID_Continue}$\u200C\u200D]*$/u).test(name);
const isStep = (path) => path === '' || path.split('.').every(isName);
const isPath = (path) => (isArray(path) ? path.length > 0 && path.every(isStep) : isStep(path));
/** Un argumento que es un texto o una lista de textos. */
const toPath = (x) => (isObject(x) && typeof x[Symbol.iterator] === 'function' ? [...x].map(String) : String(x));
/** Lo que hay al final de una ruta, o nada si no se llega. */
const walk = (value, path) => {
  if (path === '') return value;
  for (const name of path.split('.')) {
    if ((typeof value === 'string' || isArray(value)) && name === 'length') value = value.length;
    else if (faro.peek(value, 'Blob') && (name === 'size' || name === 'type')) value = value[name];
    else if (faro.peek(value, 'File') && (name === 'name' || name === 'lastModified')) value = value[name];
    else if (isObject(value) && hasOwn(value, name)) value = value[name];
    else return undefined;
    if (value === undefined) return undefined;
  }
  return value;
};
/** La clave que dice una ruta: `undefined` si no hay nada y `null` si lo que hay no vale. */
const extract = (value, path) => {
  if (!isArray(path)) { const found = walk(value, path); return found === undefined ? undefined : encode(found); }
  const all = path.map((one) => walk(value, one));
  return all.includes(undefined) ? undefined : encode(all);
};
/** Las claves con las que un valor está en un índice. */
const entriesOf = (value, { keyPath, multiEntry }) => {
  const found = multiEntry ? walk(value, keyPath) : undefined;
  if (isArray(found)) return [...new Set(found.map((x) => encode(x)))].filter((key) => key !== null);
  const key = extract(value, keyPath);
  return key === undefined || key === null ? [] : [key];
};
/** Si se puede poner una clave en ese sitio. */
const canInject = (value, path) => {
  const names = path.split('.'), last = names.pop();
  for (const name of names) {
    if (!isObject(value)) return false;
    if (!hasOwn(value, name)) return true;
    value = value[name];
  }
  return isObject(value) && !isArray(value) && (!hasOwn(value, last) || value[last] === undefined);
};
const inject = (value, path, key) => {
  const names = path.split('.'), last = names.pop(), put = (to, name, value) => Object.defineProperty(to, name, { value, writable: true, enumerable: true, configurable: true });
  for (const name of names) { if (!hasOwn(value, name)) put(value, name, {}); value = value[name]; }
  put(value, last, key);
};
// En el disco una ruta es un texto: vacío si no hay, con `s` delante si es una y con `a` si son varias.
const packPath = (path) => (path === null ? '' : isArray(path) ? 'a' + JSON.stringify(path) : 's' + path);
const unpackPath = (text) => (text === '' ? null : text[0] === 'a' ? JSON.parse(text.slice(1)) : text.slice(1));

faro.keys = { need, isBinary, encode, decode, compare, keyOf, limits, limitsOf, NUMBER, isObject, isPath, toPath, extract, entriesOf, canInject, inject, packPath, unpackPath };
