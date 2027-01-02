// `caches`: respuestas guardadas por la página, por nombre y por dirección. Van en una base de datos más, que `indexedDB` no enseña.
//
// Tiene tres almacenes: los nombres, con el número de cada uno; lo que se sabe de cada respuesta, y los cuerpos, que solo se leen cuando se piden. La clave
// de una respuesta es el número de su caché y su dirección sin fragmento: como en Chromium, de cada dirección solo hay una.
const G = globalThis, { fail } = faro, { publish, made, illegal, on } = faro.streams, { need, isObject } = faro.keys, { checked, troubleOf, reasonOf, opening, connections, running, bytesFrom } = faro.database;
if (!faro.isSecure()) return;

// ---------------------------------------------------------------------- la base

let base = null;
/** La base abierta: `{id, stores}`. Se abre la primera vez que hace falta. */
const connect = () => (base ??= new Promise((ok, no) => {
  const id = faro.canStore() ? faro.databaseOpen('', 1, false, true) : undefined;
  const failed = (cause) => { base = null; no(cause); };
  if (id === undefined) { failed(new DOMException('Cache storage is disabled in this context.', 'SecurityError')); return; }
  opening.set(id, {
    failed,
    opened(connection, upgrade, stores) {
      let ids = stores.map(([id]) => id);
      if (upgrade !== null) {
        try { ids = ['nombres', 'respuestas', 'cuerpos'].map((name) => checked(faro.databaseCreateStore(upgrade, name, '', true))); checked(faro.databaseCommit(upgrade)); } catch (e) { faro.databaseAbort(upgrade); failed(reasonOf(e)); return; }
      }
      connections.set(connection, { closed() { base = null; } });
      const own = { id: connection, stores: ids };
      ok(own);
      // Una caché que se borró mientras alguien la seguía usando puede haber dejado algo.
      if (upgrade === null) begin(own, true, (t) => { const known = new Set(all(t, 0).map(([, , [id]]) => id)); for (let low; ;) { const [key] = rows(t, 1, low, undefined, 0, null, 1); if (key === undefined) return; const id = faro.keyNumber(key, 0); if (!known.has(id)) wipe(t, id); low = prefix(id + 1); } }).catch(() => {});
    },
  });
}));
/** Hace algo de una vez en una transacción, cuando le llegue el turno. */
const begin = (own, isWrite, work) => new Promise((ok, no) => {
  const begun = faro.databaseBegin(own.id, own.stores, isWrite, false);
  if (troubleOf(begun)) { no(new DOMException('Unexpected internal error.', 'UnknownError')); return; }
  const [id, isReady] = begun, t = { id, stores: own.stores };
  const go = () => {
    running.delete(id);
    try { const out = work(t); checked(faro.databaseCommit(id)); ok(out); } catch (e) { faro.databaseAbort(id); no(reasonOf(e)); }
  };
  if (isReady) go(); else running.set(id, { go });
});
const use = async (isWrite, work) => begin(await connect(), isWrite, work);

const prefix = (id) => faro.numberKey(id), keyOf = (id, url) => prefix(id) + faro.textKey(faro.bareUrl(url));
const rows = (t, store, low, high, flags = 4, after = null, most = 256) => checked(faro.databaseRows(t.id, t.stores[store], 0, low, high, false, false, flags, after?.[0], after?.[0], 0, most));
/** Todos los registros de un trozo, como `[clave, clave, lista]`. */
const all = (t, store, low, high) => {
  const out = [];
  for (let after = null; ;) {
    const found = rows(t, store, low, high, 4, after);
    if (!found.length) return out;
    for (let i = 0; i < found.length; i += 3) out.push(found.slice(i, i + 3));
    after = [found.at(-3)];
  }
};
const save = (t, store, key, list) => checked(faro.databasePut(t.id, t.stores[store], key, bytesFrom(list), [], false));
const erase = (t, store, low, high = low) => checked(faro.databaseDelete(t.id, t.stores[store], low, high, false, false));
const wipe = (t, id) => { for (const store of [1, 2]) erase(t, store, prefix(id), prefix(id) + '\xff'); };
const idOf = (t, name) => { const [, , list] = rows(t, 0, faro.textKey(name), faro.textKey(name)); return list?.[0]; };

// ---------------------------------------------------------------------- qué respuesta es para quién

const toRequest = (input) => (faro.peek(input, 'Request') ? input : new Request(input));
const options = (o) => { o = isObject(o) ? o : {}; return { ignoreSearch: !!o.ignoreSearch, ignoreMethod: !!o.ignoreMethod, ignoreVary: !!o.ignoreVary }; };
const bare = (url) => faro.bareUrl(url).split('?')[0];
const pairs = (list) => { const out = []; for (let i = 0; i < list.length; i += 2) out.push([list[i], list[i + 1]]); return out; };
// Cada respuesta es una lista: orden, dirección, tipo, estado, texto, dirección final, si hubo redirección, si tiene cuerpo, cuántas cabeceras tiene la
// petición, y las dos listas de cabeceras.
const read = (key, [order, url, type, status, statusText, finalUrl, redirected, hasBody, count, ...rest]) => ({ key, order, url, type, status, statusText, finalUrl, redirected, hasBody, asked: pairs(rest.slice(0, count)), headers: pairs(rest.slice(count)) });
const varies = (e, request) => {
  const vary = e.headers.find(([name]) => name === 'vary')?.[1] ?? '', asked = faro.headersOf(e.asked);
  return vary.split(',').map((name) => name.trim()).some((name) => name && asked.get(name) !== request.headers.get(name));
};
/** Las que valen para una petición, en el orden en que se guardaron. */
const find = (t, id, request, o) => {
  let found;
  if (!request) found = all(t, 1, prefix(id), prefix(id) + '\xff');
  else if (request.method !== 'GET' && !o.ignoreMethod) return [];
  else if (o.ignoreSearch) { const low = prefix(id) + faro.textKey(bare(request.url)).slice(0, -1); found = all(t, 1, low, low + '\xff'); } else found = all(t, 1, keyOf(id, request.url), keyOf(id, request.url));
  return found.map(([key, , list]) => read(key, list)).filter((e) => !request || ((!o.ignoreSearch || bare(e.url) === bare(request.url)) && (o.ignoreVary || !varies(e, request)))).sort((a, b) => a.order - b.order);
};
const respond = (t, e) => faro.newResponse({ status: e.status, statusText: e.statusText, headers: faro.headersOf(e.headers), url: e.finalUrl, type: e.type, redirected: e.redirected }, e.hasBody ? rows(t, 2, e.key, e.key)[2][0] : null);
/** Lo que hay que guardar de una respuesta. Sus octetos se gastan. */
const prepare = async (request, response) => {
  const parts = faro.peek(response, 'Response'), bytes = await faro.takeBody(response), asked = [...request.headers].flat();
  return [request.url, (order) => [order, request.url, parts.type, parts.status, parts.statusText, parts.url, parts.redirected, bytes !== null, asked.length, ...asked, ...[...parts.headers].flat()], bytes];
};
const store = (t, id, entries) => {
  for (const [url, list, bytes] of entries) {
    const key = keyOf(id, url), order = checked(faro.databaseNextKey(t.id, t.stores[1]));
    save(t, 1, key, list(order));
    if (bytes === null) erase(t, 2, key); else save(t, 2, key, [bytes]);
  }
};
const checkRequest = (request, what) => {
  const scheme = request.url.split(':')[0];
  if (scheme !== 'http' && scheme !== 'https') throw new TypeError(`${what}Request scheme '${scheme}' is unsupported`);
  if (request.method !== 'GET') throw new TypeError(`${what}Request method '${request.method}' is unsupported`);
};
const checkResponse = (response, what) => {
  if ((response.headers.get('vary') ?? '').split(',').some((name) => name.trim() === '*')) throw new TypeError(`${what}Vary header contains *`);
  if (response.status === 206) throw new TypeError(`${what}Partial response (status code 206) is unsupported`);
  if (response.bodyUsed || response.body?.locked) throw new TypeError(`${what}Response body is already used`);
};

// ---------------------------------------------------------------------- las clases

const forbid = (key, name) => { if (key !== made) throw new TypeError(`Failed to construct '${name}': Illegal constructor`); };
class Cache {
  #id;
  constructor(key, id) { forbid(key, 'Cache'); this.#id = id; }
  async match(request, o = undefined) { need(arguments, 1, 'match', 'Cache'); const id = this.#id; request = toRequest(request); o = options(o); return use(false, (t) => { const [e] = find(t, id, request, o); return e && respond(t, e); }); }
  async matchAll(request = undefined, o = undefined) { const id = this.#id; request = request === undefined ? null : toRequest(request); o = options(o); return use(false, (t) => Object.freeze(find(t, id, request, o).map((e) => respond(t, e)))); }
  async add(request) { need(arguments, 1, 'add', 'Cache'); return Cache.#fetch(this.#id, [request], on('add', 'Cache')); }
  async addAll(requests) { need(arguments, 1, 'addAll', 'Cache'); return Cache.#fetch(this.#id, [...requests], on('addAll', 'Cache')); }
  static async #fetch(id, list, what) {
    const requests = list.map(toRequest), stop = new AbortController();
    for (const request of requests) checkRequest(request, what);
    let entries;
    try {
      entries = await Promise.all(requests.map(async (request) => {
        const response = await faro.fetchPage(request.clone(), { signal: stop.signal });
        if (!response.ok) throw new TypeError(`${what}Request failed`);
        checkResponse(response, what);
        return prepare(request, response);
      }));
    } catch (e) { stop.abort(); throw e; }
    if (new Set(entries.map(([url]) => faro.bareUrl(url))).size < entries.length) fail('InvalidStateError', `${what}duplicate requests`);
    await use(true, (t) => store(t, id, entries));
  }
  async put(request, response) {
    const what = need(arguments, 2, 'put', 'Cache'), id = this.#id;
    request = toRequest(request);
    if (!faro.peek(response, 'Response')) throw new TypeError(`${what}parameter 2 is not of type 'Response'.`);
    checkRequest(request, what);
    checkResponse(response, what);
    const entry = await prepare(request, response);
    await use(true, (t) => store(t, id, [entry]));
  }
  async delete(request, o = undefined) {
    need(arguments, 1, 'delete', 'Cache');
    const id = this.#id;
    request = toRequest(request); o = options(o);
    return use(true, (t) => { const found = find(t, id, request, o); for (const { key } of found) { erase(t, 1, key); erase(t, 2, key); } return found.length > 0; });
  }
  async keys(request = undefined, o = undefined) {
    const id = this.#id;
    request = request === undefined ? null : toRequest(request); o = options(o);
    return use(false, (t) => Object.freeze(find(t, id, request, o).map((e) => new Request(e.url, { headers: e.asked }))));
  }
}
class CacheStorage {
  constructor(key) { forbid(key, 'CacheStorage'); }
  async open(name) {
    need(arguments, 1, 'open', 'CacheStorage'); name = String(name);
    return new Cache(made, await use(true, (t) => { let id = idOf(t, name); if (id === undefined) { id = checked(faro.databaseNextKey(t.id, t.stores[0])); save(t, 0, faro.textKey(name), [id]); } return id; }));
  }
  async has(name) { need(arguments, 1, 'has', 'CacheStorage'); name = String(name); return use(false, (t) => idOf(t, name) !== undefined); }
  async delete(name) {
    need(arguments, 1, 'delete', 'CacheStorage'); name = String(name);
    return use(true, (t) => { const id = idOf(t, name); if (id === undefined) return false; erase(t, 0, faro.textKey(name)); wipe(t, id); return true; });
  }
  async keys() { return use(false, (t) => all(t, 0).sort((a, b) => a[2][0] - b[2][0]).map(([key]) => faro.keyText(key, 0)[0])); }
  async match(request, o = undefined) {
    need(arguments, 1, 'match', 'CacheStorage');
    const only = isObject(o) && o.cacheName !== undefined ? String(o.cacheName) : null;
    request = toRequest(request); o = options(o);
    return use(false, (t) => {
      const ids = only === null ? all(t, 0).map(([, , [id]]) => id).sort((a, b) => a - b) : [idOf(t, only)].filter((id) => id !== undefined);
      for (const id of ids) { const [e] = find(t, id, request, o); if (e) return respond(t, e); }
      return undefined;
    });
  }
}
for (const C of [Cache, CacheStorage]) Object.defineProperty(C, 'length', { value: 0, configurable: true });
publish(Cache, CacheStorage);
const own = new CacheStorage(made);
Object.defineProperty(G, 'caches', {
  get() { return faro.canStore() ? own : fail('SecurityError', `Failed to read the 'caches' property from '${faro.isWorker() ? 'WorkerGlobalScope' : 'Window'}': ${faro.forbids('origin') ? "Cache storage is disabled because the context is sandboxed and lacks the 'allow-same-origin' flag." : "Cache storage is disabled inside 'data:' URLs."}`); },
  set: undefined, enumerable: true, configurable: true,
});
