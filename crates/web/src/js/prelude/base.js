// Lo que usa todo lo demás. Aquí no hay expresiones regulares: la página puede cambiarlas, y esto tiene que seguir funcionando.
//
// Lo mismo con el resto de la biblioteca. Las clases que se nombran en estos archivos son las de antes de que la página pudiera tocarlas, y las colecciones
// llevan sus propios métodos; pero los de los arrays y las promesas son los que haya. Lo que avisa a la página (observadores, sucesos, respuestas de la red)
// no los usa: recorre por índice, añade con `lista[lista.length] = x` y espera con `await` o con `faro.then`.
const G = globalThis;
/** Las colecciones de verdad, para las que se dan a la página. */
faro.real = { Map: G.Map, Set: G.Set };
/** `promesa.then(f, g)`, aunque la página haya cambiado `then`. */
faro.then = Function.prototype.call.bind(Promise.prototype.then);
/** `lista.join('')` y `lista.shift()`, aunque haya cambiado eso. */
faro.glue = ((join) => (list) => join(list, ''))(Function.prototype.call.bind(Array.prototype.join));
faro.shift = Function.prototype.call.bind(Array.prototype.shift);

/** `x`, si es una de las palabras de una lista (Web IDL, `enum`). */
faro.oneOf = (x, list, type, what) => { x = String(x); for (let i = 0; i < list.length; i++) if (list[i] === x) return x; throw new TypeError(`${what}The provided value '${x}' is not a valid enum value of type ${type}.`); };

/**
 * Lo que se recorre por parejas (Web IDL, `iterable<K, V>`): pone `entries`, `forEach`, `keys` y `values`. `list(objeto)` da las que hay en cada momento,
 * porque quien recorre ve los cambios, y nada si el objeto no es de los suyos.
 */
faro.pairs = (C, list) => {
  const { name, prototype } = C, own = (o) => list(o) ?? fail(), fail = () => { throw new TypeError('Illegal invocation'); };
  class Steps {
    #of; #part; #at = 0;
    constructor(of, part) { own(of); this.#of = of; this.#part = part; }
    next() {
      if (!(#of in this)) fail();
      const all = own(this.#of);
      if (this.#at >= all.length) return { done: true, value: undefined };
      const pair = all[this.#at++], part = this.#part;
      return { done: false, value: part === undefined ? [pair[0], pair[1]] : pair[part] };
    }
  }
  const steps = Steps.prototype;
  delete steps.constructor;
  Object.setPrototypeOf(steps, Object.getPrototypeOf(Object.getPrototypeOf([][Symbol.iterator]())));
  Object.defineProperty(steps, 'next', { enumerable: true });
  Object.defineProperty(steps, Symbol.toStringTag, { value: `${name} Iterator`, configurable: true });
  faro.mixin(prototype, {
    entries() { return new Steps(this); },
    forEach(callback) {
      const what = `Failed to execute 'forEach' on '${name}': `;
      own(this);
      if (!arguments.length) throw new TypeError(`${what}1 argument required, but only 0 present.`);
      if (typeof callback !== 'function') throw new TypeError(`${what}parameter 1 is not of type 'Function'.`);
      for (let i = 0, all; i < (all = own(this)).length; i++) Reflect.apply(callback, arguments[1], [all[i][1], all[i][0], this]);
    },
    keys() { return new Steps(this, 0); }, values() { return new Steps(this, 1); },
  });
  Object.defineProperty(prototype, Symbol.iterator, { value: prototype.entries, configurable: true, writable: true });
};

/** Una clase que la página no puede crear. */
faro.closed = (name, Base, members = {}) => {
  const no = () => { throw new TypeError(`Failed to construct '${name}': Illegal constructor`); };
  const c = Base ? { [name]: class extends Base { constructor() { no(); } } }[name] : { [name]: class { constructor() { no(); } } }[name];
  faro.mixin(c.prototype, members);
  faro.expose(c);
  return c;
};

/**
 * Lo mismo, para las que solo llevan datos. Cada objeto los guarda donde la página no los ve, y se leen con una propiedad del prototipo por cada nombre;
 * `[nombre, f]` si lo que se enseña es `f(dato)`, y `[nombre, f, puesto]` si sale de otro de los datos. Se crean con `faro.record(prototype, brand,
 * ...datos)`, con los de la clase de la que hereda delante.
 */
faro.dataClass = (name, names, Base, members = {}) => {
  const { prototype } = faro.closed(name, Base?.class), { constructor } = prototype, first = Base?.count ?? 0;
  let count = first;
  delete prototype.constructor;
  for (let i = 0; i < names.length; i++) {
    const [own, show, at = i] = typeof names[i] === 'string' ? [names[i]] : names[i], place = first + at;
    if (show) faro.mixin(prototype, { get [own]() { return show(faro.need(this, name, place)); } });
    else faro.fields(prototype, name, [own], place);
    count = Math.max(count, place + 1);
  }
  faro.mixin(prototype, members);
  Object.defineProperty(prototype, 'constructor', { value: constructor, writable: true, configurable: true });
  return { class: constructor, prototype, brand: Base ? `${name} ${Base.brand}` : name, count };
};

/**
 * Las que además puede escribir la página: `members` es `{ nombre: f }`, y se guarda `f(lo que escriba)`, o se queda como estaba si eso no da nada.
 * Son los datos
 * que hay a partir del puesto `first`.
 */
faro.slots = (prototype, brand, first, members) => {
  const names = Object.keys(members);
  faro.fields(prototype, brand, names, first);
  for (let i = 0; i < names.length; i++) {
    const name = names[i], read = members[name], place = first + i, { get } = Object.getOwnPropertyDescriptor(prototype, name);
    faro.properties(prototype, { [name]: { get, set(v) { const next = read(v); if (next === undefined) faro.need(this, brand, place); else faro.change(this, brand, place, next); } } });
  }
};
/** Da más datos a un objeto del que solo hay uno en cada ventana, como `navigator`: cada uno se lee con una propiedad de su prototipo. */
faro.endow = (o, brand, values) => {
  const names = Object.keys(values), first = (faro.contents(o)?.length ?? 1) - 1;
  faro.extend(o, brand, Object.values(values));
  faro.fields(Object.getPrototypeOf(o), brand, names, first);
};
/** Un objeto de una clase cerrada que recibe sucesos, con sus datos. */
faro.target = (prototype, brand, ...values) => { const o = Object.setPrototypeOf(new EventTarget(), prototype); faro.extend(o, brand, values); return o; };

/** Lo que guardan dentro los objetos de una clase, con los métodos de un `WeakMap`. Solo cabe una cosa en cada objeto. */
faro.inside = (brand, name = brand) => ({ get: (o) => faro.need(o, name), set: (o, v) => faro.store(o, brand, v), has: (o) => faro.peek(o, name) !== undefined });

/** Sirven también para los nodos de otro documento, que son de otras clases. */
faro.isElement = (e) => faro.nodeKind(e) === 'element';
faro.isShadow = (e) => faro.nodeKind(e) === 'shadow';
faro.isCharacters = (e) => faro.nodeKind(e) === 'text';

const CODES = {
  IndexSizeError: 1, HierarchyRequestError: 3, WrongDocumentError: 4, InvalidCharacterError: 5, NoModificationAllowedError: 7,
  NotFoundError: 8, NotSupportedError: 9, InUseAttributeError: 10, InvalidStateError: 11, SyntaxError: 12, InvalidModificationError: 13,
  NamespaceError: 14, InvalidAccessError: 15, TypeMismatchError: 17, SecurityError: 18, NetworkError: 19, AbortError: 20,
  URLMismatchError: 21, QuotaExceededError: 22, TimeoutError: 23, InvalidNodeTypeError: 24, DataCloneError: 25,
};
class DOMException extends Error {
  #name; #message;
  constructor(message = '', options = 'Error') {
    super(undefined, typeof options === 'object' && options ? { cause: options.cause } : undefined);
    this.#name = String(typeof options === 'object' && options ? options.name ?? 'Error' : options);
    this.#message = String(message);
  }
  get name() { return this.#name; } get message() { return this.#message; }
  static { faro.isException = (x) => #name in x; }
  get code() { return CODES[this.#name] ?? 0; }
}
for (const [name, code] of Object.entries(CODES)) {
  let out = '';
  for (const c of name.slice(0, -5)) out += c >= 'A' && c <= 'Z' && out ? '_' + c : c.toUpperCase();
  const known = { IndexSizeError: 'INDEX_SIZE_ERR', HierarchyRequestError: 'HIERARCHY_REQUEST_ERR', InUseAttributeError: 'INUSE_ATTRIBUTE_ERR', URLMismatchError: 'URL_MISMATCH_ERR' };
  faro.constants(DOMException, { [known[name] ?? out + '_ERR']: code });
}
// Las que ya no dan ningún error.
faro.constants(DOMException, { DOMSTRING_SIZE_ERR: 2, NO_DATA_ALLOWED_ERR: 6, VALIDATION_ERR: 16 });
faro.expose(DOMException);
faro.hook('exception', (message, name) => new DOMException(message, name));
const starts = [];
/**
 * Lo que depende de en qué documento se está. Se hace aquí y ahora, y otra vez en cada mundo que se copie de este: por eso tiene que dejarlo todo
 * como nuevo.
 */
faro.start = (f) => { f(); starts.push(f); };
faro.hook('start', () => { for (const f of starts) f(); });
/** La ventana, tal como la conoce la página. */
faro.view = () => faro.frameWindow(faro.ownFrame()[0]);
faro.fail = (name, message) => { throw new DOMException(message, name); };

/** Propiedades que son un atributo, según de qué clase sean. */
const text = (name) => ({
  get() { return this.getAttribute(name) ?? ''; }, set(v) { this.setAttribute(name, v); },
});
const flag = (name) => ({
  get() { return this.hasAttribute(name); }, set(v) { this.toggleAttribute(name, !!v); },
});
const parse = (v) => { const n = parseInt(v, 10); return Number.isFinite(n) ? n : null; };
const int = (name, other = 0, min = -Infinity) => ({
  get() { const n = parse(this.getAttribute(name)); return n === null || n < min ? other : n; },
  set(v) { this.setAttribute(name, String(Math.trunc(Number(v)) || 0)); },
});
const float = (name, other = 0) => ({
  get() { const n = parseFloat(this.getAttribute(name)); return Number.isFinite(n) ? n : other; },
  set(v) { this.setAttribute(name, String(Number(v))); },
});
const link = (name) => ({
  get() {
    const own = this.getAttribute(name);
    return own === null ? '' : faro.url(own.trim(), faro.baseUrl())?.[0] ?? own;
  },
  set(v) { this.setAttribute(name, v); },
});
/** Uno de unos cuantos valores; con cualquier otro, `other`, y si falta el atributo, `missing`. */
const choice = (name, values, other = '', missing = other) => ({
  get() {
    const own = this.getAttribute(name);
    if (own === null) return missing;
    const lower = own.toLowerCase();
    return values.includes(lower) ? lower : other;
  },
  set(v) { this.setAttribute(name, v); },
});
faro.reflect = { text, flag, int, float, link, choice };

/** Un `Map`, también en el orden, que no sujeta sus claves: lo que ya no tiene nadie más deja de estar. Lo que se guarda con cada una se va con ella. */
faro.LooseMap = class {
  #refs = new Set(); #entries = new WeakMap(); #limit = 64;
  /** Puede contar de más: lo que se ha perdido se quita al recorrerlo. */
  get size() { return this.#refs.size; }
  has(key) { return this.#entries.has(key); }
  get(key) { return this.#entries.get(key)?.value; }
  set(key, value) {
    const old = this.#entries.get(key);
    if (old) { old.value = value; return; }
    // Si no lo recorre nadie, aquí.
    if (this.#refs.size >= this.#limit) { this.keys(); this.#limit = Math.max(64, this.#refs.size * 2); }
    const ref = new WeakRef(key);
    this.#refs.add(ref); this.#entries.set(key, { ref, value });
  }
  delete(key) { const old = this.#entries.get(key); if (old) { this.#refs.delete(old.ref); this.#entries.delete(key); } }
  clear() { this.#refs.clear(); this.#entries = new WeakMap(); }
  /** Las claves que quedan, en una lista aparte. */
  keys() {
    const out = [];
    this.#refs.forEach((ref) => { const key = ref.deref(); if (key === undefined) this.#refs.delete(ref); else out[out.length] = key; });
    return out;
  }
  *[Symbol.iterator]() { for (const key of this.keys()) if (this.has(key)) yield [key, this.get(key)]; }
};

/**
 * Una lista que la página puede leer y nada más: por índice, con `length` y con `for…of`. No es un `Array`, así que no tiene `map` ni `push`.
 * Devuelve una función
 * que hace una a partir del array en el que está lo que enseña: cambiarlo la cambia. Si no hay quien avise de los cambios, `refresh` lo pone al día
 * cada vez que se lee.
 */
faro.listing = (name, members = {}, hasItem = true) => {
  const { prototype } = faro.closed(name);
  faro.listMembers(prototype, name, hasItem, Array.prototype.values);
  faro.mixin(prototype, members);
  return (array, refresh) => faro.listOf(prototype, name, array, refresh);
};
