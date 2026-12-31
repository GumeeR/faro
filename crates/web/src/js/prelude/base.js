// Lo que usa todo lo demás. Aquí no hay expresiones regulares: la página puede cambiarlas, y esto tiene que seguir funcionando.
const G = globalThis;

/** Publica una clase como las del navegador: con su nombre, y sin que salga al recorrer `window`. */
faro.expose = (...classes) => {
  for (const c of classes) {
    Object.defineProperty(G, c.name, { value: c, writable: true, configurable: true, enumerable: false });
    if (c.prototype && !Object.hasOwn(c.prototype, Symbol.toStringTag))
      Object.defineProperty(c.prototype, Symbol.toStringTag, { value: c.name, configurable: true });
  }
};

/** Añade a un prototipo los miembros de un objeto, tal como estén escritos. */
faro.mixin = (target, members) => {
  for (const key of Reflect.ownKeys(members)) Object.defineProperty(target, key, Object.getOwnPropertyDescriptor(members, key));
};

/** Sirven también para los nodos de otro documento, que son de otras clases. */
faro.isElement = (e) => faro.nodeKind(e) === 'element';
faro.isShadow = (e) => faro.nodeKind(e) === 'shadow';
faro.isCharacters = (e) => faro.nodeKind(e) === 'text';

/** Constantes que están en la clase y en sus objetos. */
faro.constants = (c, values) => {
  for (const [name, value] of Object.entries(values))
    for (const to of [c, c.prototype]) Object.defineProperty(to, name, { value, enumerable: true });
};

const CODES = {
  IndexSizeError: 1, HierarchyRequestError: 3, WrongDocumentError: 4, InvalidCharacterError: 5, NoModificationAllowedError: 7,
  NotFoundError: 8, NotSupportedError: 9, InUseAttributeError: 10, InvalidStateError: 11, SyntaxError: 12, InvalidModificationError: 13,
  NamespaceError: 14, InvalidAccessError: 15, TypeMismatchError: 17, SecurityError: 18, NetworkError: 19, AbortError: 20,
  URLMismatchError: 21, QuotaExceededError: 22, TimeoutError: 23, InvalidNodeTypeError: 24, DataCloneError: 25,
};
class DOMException extends Error {
  #name;
  constructor(message = '', options = 'Error') {
    super(String(message), typeof options === 'object' && options ? { cause: options.cause } : undefined);
    this.#name = String(typeof options === 'object' && options ? options.name ?? 'Error' : options);
    delete this.name;
  }
  get name() { return this.#name; }
  get code() { return CODES[this.#name] ?? 0; }
}
for (const [name, code] of Object.entries(CODES)) {
  let out = '';
  for (const c of name.slice(0, -5)) out += c >= 'A' && c <= 'Z' && out ? '_' + c : c.toUpperCase();
  const known = { IndexSizeError: 'INDEX_SIZE_ERR', HierarchyRequestError: 'HIERARCHY_REQUEST_ERR', InUseAttributeError: 'INUSE_ATTRIBUTE_ERR', URLMismatchError: 'URL_MISMATCH_ERR' };
  faro.constants(DOMException, { [known[name] ?? out + '_ERR']: code });
}
faro.expose(DOMException);
faro.hook('exception', (message, name) => new DOMException(message, name));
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
faro.properties = (prototype, members) => {
  for (const [name, d] of Object.entries(members)) Object.defineProperty(prototype, name, { configurable: true, enumerable: true, ...d });
};

/** Colecciones de JavaScript que se leen como arrays. */
faro.list = (c, get, size) => faro.mixin(c.prototype, {
  item(i) { return this[i >>> 0] ?? null; },
  [Symbol.iterator]: Array.prototype[Symbol.iterator],
});
