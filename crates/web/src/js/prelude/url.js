// `URL` y `URLSearchParams`.
const [HREF, ORIGIN, PROTOCOL, USERNAME, PASSWORD, HOST, HOSTNAME, PORT, PATHNAME, SEARCH, HASH] = Array(11).keys();
const update = Symbol('cambiar');

class URLSearchParams {
  #pairs = [];
  #owner = null;
  static { faro.isQuery = (v) => v !== null && typeof v === 'object' && #pairs in v; faro.pairs(this, (o) => (faro.isQuery(o) ? o.#pairs : undefined)); }
  constructor(init = '') {
    if (init !== null && typeof init === 'object') {
      if (init[Symbol.iterator]) {
        for (const pair of init) {
          const [name, value, ...more] = pair;
          if (value === undefined || more.length) throw new TypeError("Failed to construct 'URLSearchParams': Sequence initializer must only contain pair elements");
          this.#pairs.push([String(name), String(value)]);
        }
      } else for (const key of Object.keys(init)) this.#pairs.push([key, String(init[key])]);
    } else {
      const query = String(init);
      this.#pairs = faro.parseQuery(query[0] === '?' ? query.slice(1) : query);
    }
  }
  [update](owner, query) { this.#owner = owner; this.#pairs = faro.parseQuery(query); }
  #changed() { this.#owner?.[update](this.toString()); }
  get size() { return this.#pairs.length; }
  append(name, value) { this.#pairs.push([String(name), String(value)]); this.#changed(); }
  delete(name, value) {
    name = String(name);
    this.#pairs = this.#pairs.filter(([n, v]) => n !== name || (value !== undefined && v !== String(value)));
    this.#changed();
  }
  get(name) { return this.#pairs.find(([n]) => n === String(name))?.[1] ?? null; }
  getAll(name) { return this.#pairs.filter(([n]) => n === String(name)).map(([, v]) => v); }
  has(name, value) { return this.#pairs.some(([n, v]) => n === String(name) && (value === undefined || v === String(value))); }
  set(name, value) {
    name = String(name);
    const first = this.#pairs.find(([n]) => n === name);
    if (first) { this.#pairs = this.#pairs.filter((p) => p === first || p[0] !== name); first[1] = String(value); } else this.#pairs.push([name, String(value)]);
    this.#changed();
  }
  sort() { this.#pairs.sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)); this.#changed(); }
  toString() { return faro.writeQuery(this.#pairs); }
}

class URL {
  #parts;
  #params = null;
  constructor(url, base) {
    if (!arguments.length) throw new TypeError("Failed to construct 'URL': 1 argument required, but only 0 present.");
    const parts = base === undefined ? faro.url(String(url)) : faro.url(String(url), String(base));
    if (!parts) throw new TypeError("Failed to construct 'URL': Invalid URL");
    this.#parts = parts;
  }
  static canParse(url, base) { return !!(base === undefined ? faro.url(String(url)) : faro.url(String(url), String(base))); }
  static parse(url, base) { return URL.canParse(url, base) ? new URL(url, base) : null; }
  static createObjectURL(blob) {
    if (!arguments.length) throw new TypeError("Failed to execute 'createObjectURL' on 'URL': 1 argument required, but only 0 present.");
    return faro.blobUrl(blob) ?? (() => { throw new TypeError("Failed to execute 'createObjectURL' on 'URL': Overload resolution failed."); })();
  }
  static revokeObjectURL(url) { faro.forgetBlob(String(url)); }
  #set(part, value) {
    this.#parts = faro.changeUrl(this.#parts[HREF], part, String(value)) ?? this.#parts;
    if (part === 'search') this.#params?.[update](this, this.#parts[SEARCH].slice(1));
  }
  [update](query) { this.#parts = faro.changeUrl(this.#parts[HREF], 'search', query); }
  get href() { return this.#parts[HREF]; }
  set href(v) {
    const parts = faro.url(String(v));
    if (!parts) throw new TypeError("Failed to set the 'href' property on 'URL': Invalid URL");
    this.#parts = parts;
    this.#params?.[update](this, parts[SEARCH].slice(1));
  }
  get origin() { return this.#parts[ORIGIN]; }
  get protocol() { return this.#parts[PROTOCOL]; } set protocol(v) { this.#set('protocol', v); }
  get username() { return this.#parts[USERNAME]; } set username(v) { this.#set('username', v); }
  get password() { return this.#parts[PASSWORD]; } set password(v) { this.#set('password', v); }
  get host() { return this.#parts[HOST]; } set host(v) { this.#set('host', v); }
  get hostname() { return this.#parts[HOSTNAME]; } set hostname(v) { this.#set('hostname', v); }
  get port() { return this.#parts[PORT]; } set port(v) { this.#set('port', v); }
  get pathname() { return this.#parts[PATHNAME]; } set pathname(v) { this.#set('pathname', v); }
  get search() { return this.#parts[SEARCH]; } set search(v) { this.#set('search', v); }
  get hash() { return this.#parts[HASH]; } set hash(v) { this.#set('hash', v); }
  get searchParams() {
    if (!this.#params) { this.#params = new URLSearchParams(); this.#params[update](this, this.#parts[SEARCH].slice(1)); }
    return this.#params;
  }
  toString() { return this.href; }
  toJSON() { return this.href; }
}
faro.expose(URL, URLSearchParams);
globalThis.webkitURL = URL;

/** Las propiedades de una dirección en un objeto que la tiene en un atributo: los enlaces. */
faro.urlParts = (prototype, read, write) => {
  const parts = { protocol: PROTOCOL, username: USERNAME, password: PASSWORD, host: HOST, hostname: HOSTNAME, port: PORT, pathname: PATHNAME, search: SEARCH, hash: HASH };
  const members = { origin: { get() { return faro.url(read(this))?.[ORIGIN] ?? ''; } } };
  for (const [name, i] of Object.entries(parts))
    members[name] = {
      get() { return faro.url(read(this))?.[i] ?? (name === 'protocol' ? ':' : ''); },
      set(v) { const changed = faro.changeUrl(read(this), name, String(v)); if (changed) write(this, changed[HREF]); },
    };
  faro.properties(prototype, members);
};
