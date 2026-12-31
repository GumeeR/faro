// `fetch`, `XMLHttpRequest`, `Blob` y las codificaciones. Los octetos van en textos en los que cada unidad es uno.
const G = globalThis, { expose } = faro;

/** Los octetos de un ArrayBuffer, de una vista o de un Blob. */
const bytesOf = (v) => (v instanceof Blob ? contents.get(v) : faro.fromArray(v));
const { toArray } = faro, isBuffer = (v) => v instanceof ArrayBuffer || ArrayBuffer.isView(v);
faro.bytesOf = bytesOf;

G.btoa = function btoa(s) { return faro.btoa(String(s)) ?? faro.fail('InvalidCharacterError', "Failed to execute 'btoa' on 'Window': The string to be encoded contains characters outside of the Latin1 range."); };
G.atob = function atob(s) { return faro.atob(String(s)) ?? faro.fail('InvalidCharacterError', "Failed to execute 'atob' on 'Window': The string to be decoded is not correctly encoded."); };
class TextEncoder {
  get encoding() { return 'utf-8'; }
  encode(s = '') { return toArray(faro.encodeUtf8(String(s))); }
  encodeInto(s, to) { let read = 0, written = 0; for (const c of String(s)) { const b = faro.encodeUtf8(c); if (written + b.length > to.length) break; for (let i = 0; i < b.length; i++) to[written++] = b.charCodeAt(i); read += c.length; } return { read, written }; }
}
/** Cuántos octetos del final son de un carácter de UTF-8 al que le falta algo. */
const unfinished = (bytes) => {
  for (let i = 1; i <= Math.min(3, bytes.length); i++) {
    const c = bytes.charCodeAt(bytes.length - i);
    if (c < 0x80) return 0;
    // Los que no pueden empezar ninguno ya están como tienen que estar.
    if (c >= 0xc0) return (c > 0xf4 || c < 0xc2 ? 1 : c >= 0xf0 ? 4 : c >= 0xe0 ? 3 : 2) > i ? i : 0;
  }
  return 0;
};
class TextDecoder {
  #encoding; #fatal; #keeps; #rest = '';
  constructor(label = 'utf-8', o = {}) {
    this.#encoding = faro.encoding(String(label));
    if (!this.#encoding) throw new RangeError(`Failed to construct 'TextDecoder': The encoding label provided ('${label}') is invalid.`);
    this.#fatal = !!o.fatal; this.#keeps = !!o.ignoreBOM;
  }
  get encoding() { return this.#encoding; } get fatal() { return this.#fatal; } get ignoreBOM() { return this.#keeps; }
  decode(v, o = {}) {
    let bytes = this.#rest + (v === undefined ? '' : bytesOf(v));
    this.#rest = '';
    // Un carácter puede llegar partido: lo que haya se deja para la próxima vez.
    const cut = o.stream && this.#encoding === 'utf-8' ? unfinished(bytes) : 0;
    if (cut) { this.#rest = bytes.slice(-cut); bytes = bytes.slice(0, -cut); }
    if (this.#fatal && this.#encoding === 'utf-8' && !faro.isUtf8(bytes)) throw new TypeError("Failed to execute 'decode' on 'TextDecoder': The encoded data was not valid.");
    return faro.decode(bytes, this.#encoding, this.#keeps);
  }
}
expose(TextEncoder, TextDecoder);

// ---------------------------------------------------------------------- Blob y File

const contents = new WeakMap(), urls = new Map();
class Blob {
  #type;
  constructor(parts = [], o = {}) {
    let out = '';
    for (const p of parts) out += p instanceof Blob || isBuffer(p) ? bytesOf(p) : faro.encodeUtf8(String(p));
    contents.set(this, out);
    this.#type = String(o?.type ?? '').toLowerCase();
  }
  get size() { return contents.get(this).length; } get type() { return this.#type; }
  text() { return Promise.resolve(faro.decode(contents.get(this), 'utf-8')); }
  arrayBuffer() { return Promise.resolve(toArray(contents.get(this)).buffer); }
  bytes() { return Promise.resolve(toArray(contents.get(this))); }
  slice(from, to, type = '') { const b = new Blob([], { type }); contents.set(b, contents.get(this).slice(from, to)); return b; }
  stream() { return streamOfBytes(contents.get(this), 65536); }
}
class File extends Blob {
  #name; #at;
  constructor(parts, name, o = {}) { super(parts, o); this.#name = String(name); this.#at = o.lastModified ?? Date.now(); }
  get name() { return this.#name; } get lastModified() { return this.#at; } get webkitRelativePath() { return ''; }
}
faro.blobUrl = (blob) => { const url = `blob:${faro.origin()}/${faro.uuid()}`; urls.set(url, blob); return url; };
/** Un Blob con unos octetos que ya están en un texto. */
faro.blobOf = (bytes) => { const b = new Blob(); contents.set(b, bytes); return b; };
faro.forgetBlob = (url) => urls.delete(url);
faro.hook('blobSource', (url) => { const blob = urls.get(url.split('#')[0]); return blob ? { type: blob.type, bytes: contents.get(blob) } : null; });
class FileReader extends EventTarget {
  readyState = 0; result = null; error = null;
  #read(blob, how) { this.readyState = 1; faro.fire(this, 'loadstart', G.ProgressEvent); faro.queueTask(() => { if (this.readyState !== 1) return; this.readyState = 2; this.result = how(contents.get(blob)); const p = { lengthComputable: true, loaded: blob.size, total: blob.size }; faro.fire(this, 'progress', G.ProgressEvent, p); faro.fire(this, 'load', G.ProgressEvent, p); faro.fire(this, 'loadend', G.ProgressEvent, p); }); }
  readAsText(b, label = 'utf-8') { this.#read(b, (s) => faro.decode(s, label) ?? faro.decode(s, 'utf-8')); }
  readAsDataURL(b) { this.#read(b, (s) => `data:${b.type || 'application/octet-stream'};base64,${faro.btoa(s)}`); }
  readAsArrayBuffer(b) { this.#read(b, (s) => toArray(s).buffer); } readAsBinaryString(b) { this.#read(b, (s) => s); }
  abort() { this.readyState = 2; this.result = null; faro.fire(this, 'abort', G.ProgressEvent); }
}
faro.constants(FileReader, { EMPTY: 0, LOADING: 1, DONE: 2 });
faro.handlers(FileReader.prototype, ['load', 'loadend', 'loadstart', 'progress', 'error', 'abort']);
expose(Blob, File, FileReader);

// ---------------------------------------------------------------------- los flujos que salen de aquí

const { then, noop, streamOf, wrapStream, newStream, setUpBytes, closeBytes, enqueueBytes, failBytes, respond, newReader, readChunk, release, cancelStream, defer, quiet, readView, tee } = faro.streams;
/** Un flujo con unos octetos, de `each` en `each`. No se copian hasta que se piden. */
const streamOfBytes = (bytes, each = Infinity) => {
  const s = newStream(), self = wrapStream(s);
  let at = 0;
  setUpBytes(s, {
    pull: () => { const piece = bytes.slice(at, at + each); at += each; if (piece) enqueueBytes(s.controller, readView(toArray(piece))); if (at >= bytes.length) { bytes = ''; closeBytes(s.controller); } },
    cancel: () => { bytes = ''; },
  }, 0, undefined);
  if (!bytes) closeBytes(s.controller);
  return self;
};
/** Todo lo que dé un flujo, como un texto de octetos. */
const drain = (stream) => {
  const s = streamOf(stream), r = newReader(s, ''), d = defer(), list = [];
  const fail = () => { release(r, ''); d.no(new TypeError('Failed to fetch')); };
  const step = () => readChunk(r, {
    chunk(value) {
      if (!faro.isBytes(value)) { quiet(cancelStream(s, new TypeError('Received a chunk that is not a Uint8Array'))); fail(); return; }
      list.push(faro.fromArray(value));
      // Un flujo que siempre tiene algo no debe llenar la pila.
      faro.queueMicrotask(step);
    },
    close() { release(r, ''); d.ok(list.length === 1 ? list[0] : list.join('')); }, error: fail,
  });
  step();
  return d.promise;
};

// ---------------------------------------------------------------------- las respuestas, según llegan

// `fetch` contesta en cuanto hay cabeceras, y el contenido va llegando después. `clone` lo reparte: cada copia es una rama, que guarda los trozos hasta
// que se los piden. Cuando no queda ninguna rama que quiera más, se corta la descarga.
const { WeakRef } = G;
const newInflow = (stop, leave) => ({ branches: new Set(), stop, leave });
const newBranch = (inflow, from) => {
  const b = { inflow, pieces: from ? [...from.pieces] : [], isOver: !!from?.isOver, failure: from?.failure ?? null, changed: noop };
  inflow.branches.add(b);
  return b;
};
const leaveBranch = (b) => { const { branches, stop, leave } = b.inflow; b.changed = noop; branches.delete(b); if (!branches.size) { stop(); leave(); } };
/** Reparte otro trozo, el final o las dos cosas. Si es que se ha cortado, `failure` hace el error, que es distinto según cómo se lea. */
const pour = (inflow, piece, isOver, failure = null) => {
  for (const b of inflow.branches) {
    if (failure) { b.failure = failure; b.pieces = []; } else if (piece) b.pieces.push(piece);
    b.isOver ||= isOver;
    b.changed();
  }
};
/** Todo lo que traiga una rama, cuando haya acabado de llegar. */
const gather = (b) => {
  const d = defer();
  b.changed = () => {
    if (!b.isOver) return;
    leaveBranch(b);
    if (b.failure) d.no(b.failure('Failed to fetch')); else d.ok(b.pieces.length === 1 ? b.pieces[0] : b.pieces.join(''));
    b.pieces = [];
  };
  b.changed();
  return d.promise;
};
/** El flujo por el que sale una rama, de trozo en trozo. Hasta que no se los piden, los trozos no salen de ella. */
const streamOfBranch = (b) => {
  const s = newStream(), self = wrapStream(s);
  let isAsked = false;
  const changed = () => {
    if (b.failure) { leaveBranch(b); failBytes(s.controller, b.failure('network error')); return; }
    if (isAsked && b.pieces.length) { isAsked = false; enqueueBytes(s.controller, readView(toArray(b.pieces.shift()))); }
    if (!b.isOver || b.pieces.length) return;
    leaveBranch(b); closeBytes(s.controller);
    if (s.controller.intos.length) respond(s.controller, 0);
  };
  setUpBytes(s, { pull: () => { isAsked = true; b.changed(); }, cancel: () => { if (b.changed === changed) leaveBranch(b); } }, 0, undefined);
  b.changed = changed;
  changed();
  return self;
};

// ---------------------------------------------------------------------- fetch

const isToken = (s) => { if (!s) return false; for (const c of s) if (c <= ' ' || c >= '\x7f' || '()<>@,;:\\"/[]?={}'.includes(c)) return false; return true; };
class Headers {
  #map = new Map();
  constructor(init) { if (init == null) return; if (typeof init !== 'object') throw new TypeError("Failed to construct 'Headers': The provided value is not of type '(record<ByteString, ByteString> or sequence<sequence<ByteString>>)'."); for (const [k, v] of init[Symbol.iterator] ? init : Object.entries(init)) this.append(k, v); }
  static #name(n) { n = String(n).toLowerCase(); if (!isToken(n)) throw new TypeError(`Failed to execute on 'Headers': Invalid name`); return n; }
  append(n, v) { n = Headers.#name(n); v = String(v).trim(); this.#map.set(n, this.#map.has(n) ? `${this.#map.get(n)}, ${v}` : v); }
  delete(n) { this.#map.delete(Headers.#name(n)); } get(n) { return this.#map.get(Headers.#name(n)) ?? null; } has(n) { return this.#map.has(Headers.#name(n)); } set(n, v) { this.#map.set(Headers.#name(n), String(v).trim()); }
  getSetCookie() { return []; } forEach(f, self) { for (const [k, v] of this) f.call(self, v, k, this); }
  *entries() { for (const k of [...this.#map.keys()].sort()) yield [k, this.#map.get(k)]; } *keys() { for (const [k] of this.entries()) yield k; } *values() { for (const [, v] of this.entries()) yield v; }
}
Headers.prototype[Symbol.iterator] = Headers.prototype.entries;

/** Cualquier cosa que se pueda mandar, como octetos y con su tipo. */
const encode = (v) => {
  if (v == null) return [null, null];
  if (v instanceof Blob) return [bytesOf(v), v.type || null];
  if (isBuffer(v)) return [bytesOf(v), null];
  if (v instanceof FormData) return faro.multipart([...v]);
  if (v instanceof URLSearchParams) return [faro.encodeUtf8(String(v)), 'application/x-www-form-urlencoded;charset=UTF-8'];
  return [faro.encodeUtf8(String(v)), 'text/plain;charset=UTF-8'];
};
// Cada cuerpo lleva sus octetos, si ya se tienen, o la rama por la que llegan; y el flujo por el que salen, si alguien lo ha pedido o si ha venido
// así: `{ bytes, branch, stream, isUsed }`.
const bodies = new WeakMap(), NONE = { bytes: null, branch: null, stream: null, isUsed: false };
const isUsed = (b) => b.isUsed || !!(b.stream && streamOf(b.stream).isDisturbed), isLocked = (b) => !!b.stream?.locked;
/** Los octetos de un cuerpo, que desde ahora está gastado. */
const take = (o, name) => {
  const b = bodies.get(o), what = `Failed to execute '${name}' on '${o instanceof Request ? 'Request' : 'Response'}': `;
  if (!b) throw new TypeError(`${what}Illegal invocation`);
  if (isUsed(b)) throw new TypeError(`${what}body stream already read`);
  if (isLocked(b)) throw new TypeError(`${what}body stream is locked`);
  if (b.bytes === null && !b.branch) return b.stream ? drain(b.stream) : '';
  const all = b.branch ? gather(b.branch) : b.bytes;
  b.bytes = ''; b.branch = null; b.isUsed = true;
  if (b.stream) spend(streamOf(b.stream));
  return all;
};
/** Deja un flujo como si alguien lo hubiera leído hasta el final. */
const spend = (s) => { quiet(cancelStream(s, undefined)); newReader(s, ''); };
/** Lo que se lleva la copia de `clone`. */
const split = (o, name) => {
  const b = bodies.get(o);
  if (isUsed(b) || isLocked(b)) throw new TypeError(`Failed to execute 'clone' on '${name}': ${name} body is already used`);
  if (b.branch) return { ...NONE, branch: newBranch(b.branch.inflow, b.branch) };
  if (b.bytes !== null || !b.stream) return { ...NONE, bytes: b.bytes };
  const [one, two] = tee(streamOf(b.stream), '', true).map(wrapStream);
  b.stream = one;
  return { ...NONE, stream: two };
};
/** Los octetos de un cuerpo que se va a guardar, o `null` si no tiene. */
faro.takeBody = (o) => { const b = bodies.get(o); return b.bytes === null && !b.branch && !b.stream ? null : take(o, 'put'); };
const parseForm = (type, bytes) => {
  const f = new FormData();
  if (type.startsWith('application/x-www-form-urlencoded')) { for (const [k, v] of faro.parseQuery(faro.decode(bytes, 'utf-8'))) f.append(k, v); return f; }
  const line = type.split('boundary=')[1]?.split('"').join('');
  if (!line) throw new TypeError('Failed to fetch');
  for (const part of bytes.split('--' + line).slice(1, -1)) {
    const at = part.indexOf('\r\n\r\n'), head = part.slice(0, at), own = (n) => { const i = head.indexOf(` ${n}="`); return i < 0 ? null : head.slice(i + n.length + 3, head.indexOf('"', i + n.length + 3)); }, content = part.slice(at + 4, -2), file = own('filename');
    if (file === null) f.append(own('name'), faro.decode(content, 'utf-8')); else { const b = new File([], file); contents.set(b, content); f.append(own('name'), b); }
  }
  return f;
};
const typeOf = (o) => o.headers.get('content-type') ?? '';
const body = {
  get bodyUsed() { return isUsed(bodies.get(this)); },
  get body() {
    const b = bodies.get(this);
    if (b.stream || (b.bytes === null && !b.branch)) return b.stream;
    b.stream = b.branch ? streamOfBranch(b.branch) : streamOfBytes(b.bytes);
    if (b.isUsed) spend(streamOf(b.stream));
    return b.stream;
  },
  async arrayBuffer() { return toArray(await take(this, 'arrayBuffer')).buffer; }, async bytes() { return toArray(await take(this, 'bytes')); },
  async blob() { const bytes = await take(this, 'blob'), b = new Blob([], { type: typeOf(this) }); contents.set(b, bytes); return b; },
  async text() { return faro.decode(await take(this, 'text'), 'utf-8'); }, async json() { return JSON.parse(faro.decode(await take(this, 'json'), 'utf-8')); },
  async formData() { return parseForm(typeOf(this), await take(this, 'formData')); },
};
class Request {
  #o;
  constructor(input, init = {}) {
    const from = input instanceof Request ? input : null, url = from ? from.url : faro.url(String(input), faro.baseUrl())?.[0];
    if (!url) throw new TypeError(`Failed to construct 'Request': Failed to parse URL from ${input}`);
    let method = String(init.method ?? from?.method ?? 'GET');
    if (['DELETE', 'GET', 'HEAD', 'OPTIONS', 'POST', 'PUT'].includes(method.toUpperCase())) method = method.toUpperCase();
    if (!isToken(method)) throw new TypeError(`Failed to construct 'Request': '${method}' is not a valid HTTP method.`);
    const headers = new Headers(init.headers ?? from?.headers);
    if (init.body != null && (method === 'GET' || method === 'HEAD')) throw new TypeError("Failed to construct 'Request': Request with GET/HEAD method cannot have body.");
    const what = "Failed to construct 'Request': ", old = from ? bodies.get(from) : NONE, isNew = init.body !== undefined && init.body !== null, own = isNew ? streamOf(init.body) : null;
    if (!isNew && (isUsed(old) || isLocked(old))) throw new TypeError(`${what}Cannot construct a Request with a Request object that has already been used.`);
    if (own && init.duplex === undefined) throw new TypeError(`${what}The \`duplex\` member must be specified for a request with a streaming body`);
    if (own && (own.reader || own.isDisturbed)) throw new TypeError(`${what}Response body object should not be disturbed or locked`);
    const [bytes, type] = isNew ? own ? [null, null] : encode(init.body) : [old.bytes, null];
    if (type && !headers.has('content-type')) headers.set('content-type', type);
    bodies.set(this, { bytes, stream: own ? init.body : bytes === null ? old.stream : null, isUsed: false });
    // El cuerpo se muda: el de antes queda gastado.
    if (!isNew && (old.bytes !== null || old.stream)) bodies.set(from, { bytes: '', stream: null, isUsed: true });
    this.#o = { url, method, headers, signal: init.signal ?? from?.signal ?? new AbortController().signal, mode: init.mode ?? from?.mode ?? 'cors', credentials: init.credentials ?? from?.credentials ?? 'same-origin', cache: init.cache ?? 'default', redirect: init.redirect ?? 'follow', referrer: init.referrer ?? 'about:client', referrerPolicy: init.referrerPolicy ?? '', integrity: init.integrity ?? '', keepalive: !!init.keepalive, destination: '' };
  }
  static { for (const k of ['url', 'method', 'headers', 'signal', 'mode', 'credentials', 'cache', 'redirect', 'referrer', 'referrerPolicy', 'integrity', 'keepalive', 'destination']) Object.defineProperty(this.prototype, k, { get() { return this.#o[k]; }, configurable: true, enumerable: true }); }
  get duplex() { return 'half'; }
  clone() { const own = split(this, 'Request'), r = new Request(this.#o.url, this.#o); bodies.set(r, own); return r; }
}
/** Una respuesta de la que ya se tiene el principio. */
let arriving;
class Response {
  #o;
  constructor(b = null, init = {}) {
    const what = "Failed to construct 'Response': ", from = b ? streamOf(b) : null;
    if (from && (from.reader || from.isDisturbed)) throw new TypeError(`${what}Response body object should not be disturbed or locked`);
    const [bytes, type] = from ? [null, null] : encode(b), status = init.status ?? 200, headers = new Headers(init.headers);
    if (status < 200 || status > 599) throw new RangeError(`Failed to construct 'Response': The status provided (${status}) is outside the range [200, 599].`);
    if (b !== null && b !== undefined && [204, 205, 304].includes(status)) throw new TypeError(`${what}Response with null body status cannot have body`);
    if (type && !headers.has('content-type')) headers.set('content-type', type);
    bodies.set(this, { bytes, stream: from ? b : null, isUsed: false });
    this.#o = { status, statusText: String(init.statusText ?? ''), headers, url: '', type: 'default', redirected: false };
  }
  static #from(o, bytes, own = { ...NONE, bytes }) { const r = new Response(); Object.assign(r.#o, o); bodies.set(r, own); return r; }
  static { faro.newResponse = (o, bytes) => Response.#from(o, bytes); arriving = (o, branch) => Response.#from(o, null, { ...NONE, branch }); faro.partsOf = (r) => [r.#o]; }
  static { for (const k of ['status', 'statusText', 'headers', 'url', 'type', 'redirected']) Object.defineProperty(this.prototype, k, { get() { return this.#o[k]; }, configurable: true, enumerable: true }); }
  get ok() { return this.status >= 200 && this.status < 300; }
  clone() { const own = split(this, 'Response'); return Response.#from({ ...this.#o, headers: new Headers(this.headers) }, null, own); }
  static error() { return Response.#from({ type: 'error', status: 0 }, null); }
  static json(v, init = {}) { const r = new Response(JSON.stringify(v), init); if (!new Headers(init.headers).has('content-type')) r.headers.set('content-type', 'application/json'); return r; }
  static redirect(url, status = 302) { return Response.#from({ status, headers: new Headers({ location: faro.url(String(url), faro.baseUrl())[0] }) }, null); }
}
for (const c of [Request, Response]) faro.mixin(c.prototype, body);
expose(Headers, Request, Response);

/**
 * Pide algo y llama a `hear(head, piece, isLast, why)` según llega: el principio de la respuesta, que solo viene la primera vez, más contenido, si ya no
 * hay más y, si se ha cortado, el motivo. Puede venir todo junto. Devuelve cómo dejarlo a medias.
 */
const load = (url, method, headers, bytes, hear, policy = []) => {
  if (url.startsWith('blob:')) {
    let blob = urls.get(url.split('#')[0]);
    if (!blob) { const other = faro.blobSource(url); if (other) { blob = new Blob([], { type: other.type }); contents.set(blob, other.bytes); } }
    if (!blob && faro.isWorker()) return ask(url, method, headers, bytes, hear, policy);
    let live = true;
    faro.queueTask(() => {
      if (!live) return;
      if (blob) hear({ url, status: 200, statusText: 'OK', kind: 'basic', mime: blob.type, charset: null, headers: [['content-type', blob.type], ['content-length', String(blob.size)]], length: blob.size }, bytesOf(blob), true);
      else hear(null, '', true, 'no existe');
    });
    return () => { live = false; };
  }
  return ask(url, method, headers, bytes, hear, policy);
};
const ask = (url, method, headers, bytes, hear, policy) => { const id = faro.fetch(url, method, [...headers], bytes, hear, policy); return () => faro.abort(id); };
G.fetch = function fetch(input, init) {
  return new Promise((ok, no) => {
    let r;
    try { r = new Request(input, init); } catch (e) { throw e instanceof TypeError ? new TypeError(String(e.message).replace("Failed to construct 'Request'", "Failed to execute 'fetch' on 'Window'")) : e; }
    const { signal, url } = r;
    if (signal.aborted) return no(signal.reason);
    let stop = noop, isOver = false, arrived = null;
    const leave = faro.onAbort(signal, () => {
      isOver = true; stop(); no(signal.reason);
      // Lo que nadie haya leído todavía también se pierde.
      const inflow = arrived?.deref();
      if (inflow) pour(inflow, '', true, () => signal.reason);
    });
    const send = (bytes) => {
      if (isOver) return;
      let inflow = null;
      stop = load(url, r.method, r.headers, bytes, (a, piece, isLast, why) => {
        if (why !== undefined) faro.log('error', `No se ha podido cargar ${url}: ${why}`);
        if (a) {
          const hasBody = ![0, 101, 204, 205, 304].includes(a.status);
          // La señal puede durar más que la respuesta: que no la guarde.
          if (hasBody) { inflow = newInflow(stop, leave); arrived = new WeakRef(inflow); } else leave();
          ok(arriving(partsOf(a, url), hasBody ? newBranch(inflow) : null));
        }
        if (inflow) pour(inflow, piece, isLast, why === undefined ? null : (text) => new TypeError(text));
        else if (why !== undefined) { leave(); no(new TypeError('Failed to fetch')); }
      }, [r.mode, r.credentials, r.redirect, r.cache]);
    };
    const { bytes, stream } = bodies.get(r);
    // Lo que se manda por un flujo se junta antes: el servidor lo recibe entero.
    if (bytes === null && stream) then(drain(stream), send, no); else send(bytes);
  });
};
/** Lo que se sabe de una respuesta por su principio, si se pidió esa dirección. */
const partsOf = (a, asked) => {
  const headers = new Headers(a.headers), url = a.url.split('#')[0];
  if (a.mime && !headers.has('content-type')) headers.set('content-type', a.mime + (a.charset ? '; charset=' + a.charset : ''));
  return { status: a.status, statusText: a.statusText, headers, url: a.kind.startsWith('opaque') ? '' : url, type: a.kind, redirected: url !== asked.split('#')[0] };
};
faro.fetchPage = G.fetch;

// ---------------------------------------------------------------------- XMLHttpRequest

class XMLHttpRequestEventTarget extends EventTarget {}
faro.handlers(XMLHttpRequestEventTarget.prototype, ['abort', 'error', 'load', 'loadend', 'loadstart', 'progress', 'timeout']);
class XMLHttpRequestUpload extends XMLHttpRequestEventTarget {}
class XMLHttpRequest extends XMLHttpRequestEventTarget {
  #state = 0; #method; #url; #headers; #answer = null; #stop = null; #mime = null; #timer = 0; #upload = new XMLHttpRequestUpload();
  /** Cambia al empezar una petición y al dejarla: así se sabe si lo que llega es de la que está en marcha. */
  #turn = 0;
  /** Lo que ha llegado, cuántos octetos son y de cuántos se ha avisado. Mientras corra `#pause` no se avisa de más. */
  #pieces = []; #loaded = 0; #told = 0; #pause = 0;
  /** Los trozos que ya se han pasado a texto, ese texto y los octetos de un carácter al que le falta algo. */
  #read = 0; #text = ''; #rest = '';
  /** Lo que da `response`, que es siempre lo mismo. */
  #made = null;
  timeout = 0; withCredentials = false; responseType = '';
  get upload() { return this.#upload; } get readyState() { return this.#state; } get status() { return this.#answer?.status ?? 0; } get statusText() { return this.#answer?.statusText ?? ''; } get responseURL() { return this.#answer?.url.split('#')[0] ?? ''; }
  open(method, url) { const full = faro.url(String(url), faro.baseUrl())?.[0]; if (!full) faro.fail('SyntaxError', "Failed to execute 'open' on 'XMLHttpRequest': Invalid URL"); this.#quit(); this.#method = String(method).toUpperCase(); this.#url = full; this.#headers = new Headers(); this.#to(1); }
  setRequestHeader(n, v) { if (this.#state !== 1) faro.fail('InvalidStateError', "Failed to execute 'setRequestHeader' on 'XMLHttpRequest': The object's state must be OPENED."); this.#headers.append(n, v); }
  overrideMimeType(m) { this.#mime = m; }
  #to(state) { this.#state = state; faro.fire(this, 'readystatechange'); }
  /** Ya no hay nada en marcha. */
  #settle() {
    if (this.#timer) faro.clearTimer(this.#timer);
    if (this.#pause) faro.clearTimer(this.#pause);
    this.#timer = this.#pause = 0; this.#stop = null;
  }
  /** Deja la petición que hubiera, y lo que haya traído, sin avisar a nadie. */
  #quit() {
    this.#stop?.(); this.#settle();
    this.#turn++; this.#answer = this.#made = null; this.#pieces = []; this.#text = this.#rest = '';
    this.#loaded = this.#told = this.#read = 0;
  }
  #end(name) { this.#quit(); this.#to(4); faro.fire(this, name, G.ProgressEvent); faro.fire(this, 'loadend', G.ProgressEvent); }
  send(data = null) {
    if (this.#state !== 1 || this.#stop) faro.fail('InvalidStateError', "Failed to execute 'send' on 'XMLHttpRequest': The object's state must be OPENED.");
    const [bytes, type] = this.#method === 'GET' || this.#method === 'HEAD' ? [null, null] : encode(data), turn = ++this.#turn;
    if (type && !this.#headers.has('content-type')) this.#headers.set('content-type', type);
    this.#stop = noop;
    faro.fire(this, 'loadstart', G.ProgressEvent);
    if (this.#turn !== turn) return;
    this.#stop = load(this.#url, this.#method, this.#headers, bytes, (...news) => this.#hear(turn, ...news), ['cors', this.withCredentials ? 'include' : 'same-origin']);
    if (this.timeout) this.#timer = faro.setTimer(() => this.#end('timeout'), this.timeout, false, []);
  }
  /** Atiende lo que llega. Cualquier aviso puede dejar la petición o empezar otra, y entonces lo demás ya no hay que contarlo. */
  #hear(turn, a, piece, isLast, why) {
    if (a) { this.#answer = a; this.#to(2); }
    if (this.#turn !== turn) return;
    if (why !== undefined) { this.#end('error'); return; }
    if (piece) { this.#pieces.push(piece); this.#loaded += piece.length; }
    if (!this.#pause) this.#tell(turn);
    else if (isLast && this.#told !== this.#loaded) faro.fire(this, 'progress', G.ProgressEvent, this.#progress());
    if (!isLast || this.#turn !== turn) return;
    const p = this.#progress();
    this.#settle();
    this.#to(4);
    if (this.#turn !== turn) return;
    faro.fire(this, 'load', G.ProgressEvent, p); faro.fire(this, 'loadend', G.ProgressEvent, p);
  }
  #progress() { const { length } = this.#answer, isKnown = length > 0 && this.#loaded <= length; return { lengthComputable: isKnown, loaded: this.#loaded, total: isKnown ? length : 0 }; }
  /** Avisa de lo que ha llegado, si hay algo nuevo, y no deja que se vuelva a avisar hasta dentro de un rato. */
  #tell(turn) {
    if (this.#told === this.#loaded) return;
    this.#told = this.#loaded;
    this.#pause = faro.setTimer(() => { this.#pause = 0; this.#tell(turn); }, 50, false, []);
    this.#to(3);
    if (this.#turn === turn) faro.fire(this, 'progress', G.ProgressEvent, this.#progress());
  }
  abort() { if (this.#stop) this.#end('abort'); if (this.#state === 4) { this.#quit(); this.#state = 0; } }
  getResponseHeader(n) { return this.#answer ? new Headers(this.#answer.headers).get(n) ?? (String(n).toLowerCase() === 'content-type' ? this.#answer.mime : null) : null; }
  getAllResponseHeaders() { return this.#answer ? [...new Headers(this.#answer.headers)].map(([k, v]) => `${k}: ${v}\r\n`).join('') : ''; }
  #bytes() { return this.#pieces.length === 1 ? this.#pieces[0] : this.#pieces.join(''); }
  /** El texto de lo que ha llegado. El carácter que esté a medias no sale hasta tenerlo entero. */
  #decode() {
    if (!this.#answer) return '';
    const label = faro.encoding(this.#mime?.split('charset=')[1] ?? this.#answer.charset ?? 'utf-8') ?? 'utf-8', isLast = this.#state === 4;
    if (this.#read === this.#pieces.length && !(isLast && this.#rest)) return this.#text;
    if (label !== 'utf-8') this.#text = faro.decode(this.#bytes(), label);
    else {
      const bytes = this.#rest + this.#pieces.slice(this.#read).join(''), whole = bytes.length - (isLast ? 0 : unfinished(bytes));
      // La marca de orden solo lo es al principio.
      this.#text += faro.decode(bytes.slice(0, whole), label, this.#text !== '');
      this.#rest = bytes.slice(whole);
    }
    this.#read = this.#pieces.length;
    return this.#text;
  }
  get responseText() { if (this.responseType && this.responseType !== 'text') faro.fail('InvalidStateError', "Failed to read the 'responseText' property from 'XMLHttpRequest': The value is only accessible if the object's 'responseType' is '' or 'text'."); return this.#decode(); }
  get responseXML() { const m = this.#mime ?? this.#answer?.mime ?? ''; return this.#state === 4 && this.#answer && (m.includes('xml') || m.includes('html')) ? new DOMParser().parseFromString(this.#decode(), m.split(';')[0]) : null; }
  get response() {
    if (!this.responseType || this.responseType === 'text') return this.#decode();
    if (this.#state !== 4 || !this.#answer) return null;
    switch (this.responseType) {
      case 'json': try { return JSON.parse(this.#decode()); } catch { return null; }
      case 'arraybuffer': return (this.#made ??= toArray(this.#bytes()).buffer);
      case 'blob': if (!this.#made) { this.#made = new Blob([], { type: this.#answer.mime ?? '' }); contents.set(this.#made, this.#bytes()); } return this.#made;
      case 'document': return (this.#made ??= this.responseXML);
      default: return this.#decode();
    }
  }
}
faro.constants(XMLHttpRequest, { UNSENT: 0, OPENED: 1, HEADERS_RECEIVED: 2, LOADING: 3, DONE: 4 });
faro.handlers(XMLHttpRequest.prototype, ['readystatechange']);
expose(XMLHttpRequestEventTarget, XMLHttpRequestUpload, XMLHttpRequest);
