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
    if (o.stream && this.#encoding === 'utf-8') {
      // Un carácter puede llegar partido: lo que falte se deja para la próxima vez.
      for (let i = 1; i <= Math.min(3, bytes.length); i++) {
        const c = bytes.charCodeAt(bytes.length - i);
        if (c < 0x80) break;
        if (c >= 0xc0) { if ((c >= 0xf0 ? 4 : c >= 0xe0 ? 3 : 2) > i) { this.#rest = bytes.slice(-i); bytes = bytes.slice(0, -i); } break; }
      }
    }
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

const { then, noop, streamOf, wrapStream, newStream, setUpBytes, closeBytes, enqueueBytes, newReader, readChunk, release, cancelStream, defer, quiet, readView, tee } = faro.streams;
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
// Cada cuerpo lleva sus octetos, si ya se tienen, y el flujo por el que salen, si alguien lo ha pedido o si ha venido así: `{ bytes, stream, isUsed }`.
const bodies = new WeakMap(), NONE = { bytes: null, stream: null, isUsed: false };
const isUsed = (b) => b.isUsed || !!(b.stream && streamOf(b.stream).isDisturbed), isLocked = (b) => !!b.stream?.locked;
/** Los octetos de un cuerpo, que desde ahora está gastado. */
const take = (o, name) => {
  const b = bodies.get(o), what = `Failed to execute '${name}' on '${o instanceof Request ? 'Request' : 'Response'}': `;
  if (!b) throw new TypeError(`${what}Illegal invocation`);
  if (isUsed(b)) throw new TypeError(`${what}body stream already read`);
  if (isLocked(b)) throw new TypeError(`${what}body stream is locked`);
  if (b.bytes === null) return b.stream ? drain(b.stream) : '';
  const { bytes } = b;
  b.isUsed = true;
  if (b.stream) quiet(cancelStream(streamOf(b.stream), undefined));
  return bytes;
};
/** Lo que se lleva la copia de `clone`. */
const split = (o, name) => {
  const b = bodies.get(o);
  if (isUsed(b) || isLocked(b)) throw new TypeError(`Failed to execute 'clone' on '${name}': ${name} body is already used`);
  if (b.bytes !== null || !b.stream) return { ...NONE, bytes: b.bytes };
  const [one, two] = tee(streamOf(b.stream), '', true).map(wrapStream);
  b.stream = one;
  return { ...NONE, stream: two };
};
/** Los octetos de un cuerpo que se va a guardar, o `null` si no tiene. */
faro.takeBody = (o) => { const b = bodies.get(o); return b.bytes === null && !b.stream ? null : take(o, 'put'); };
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
  get body() { const b = bodies.get(this); if (b.bytes === null) return b.stream; return (b.stream ??= streamOfBytes(b.bytes)); },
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
  static { faro.newResponse = (o, bytes) => Response.#from(o, bytes); faro.partsOf = (r) => [r.#o, bodies.get(r)]; }
  static { for (const k of ['status', 'statusText', 'headers', 'url', 'type', 'redirected']) Object.defineProperty(this.prototype, k, { get() { return this.#o[k]; }, configurable: true, enumerable: true }); }
  get ok() { return this.status >= 200 && this.status < 300; }
  clone() { const own = split(this, 'Response'); return Response.#from({ ...this.#o, headers: new Headers(this.headers) }, null, own); }
  static error() { return Response.#from({ type: 'error', status: 0 }, null); }
  static json(v, init = {}) { const r = new Response(JSON.stringify(v), init); if (!new Headers(init.headers).has('content-type')) r.headers.set('content-type', 'application/json'); return r; }
  static redirect(url, status = 302) { return Response.#from({ status, headers: new Headers({ location: faro.url(String(url), faro.baseUrl())[0] }) }, null); }
}
for (const c of [Request, Response]) faro.mixin(c.prototype, body);
expose(Headers, Request, Response);

/** Pide algo y llama a `done` con la respuesta o a `failed` con el motivo. Devuelve cómo dejarlo a medias. */
const load = (url, method, headers, bytes, done, failed, policy = []) => {
  if (url.startsWith('blob:')) {
    let blob = urls.get(url.split('#')[0]);
    if (!blob) { const other = faro.blobSource(url); if (other) { blob = new Blob([], { type: other.type }); contents.set(blob, other.bytes); } }
    if (!blob && faro.isWorker()) return ask(url, method, headers, bytes, done, failed, policy);
    let live = true;
    faro.queueTask(() => { if (live) blob ? done({ url, status: 200, statusText: 'OK', kind: 'basic', mime: blob.type, charset: null, headers: [['content-type', blob.type], ['content-length', String(blob.size)]], body: bytesOf(blob) }) : failed('no existe'); });
    return () => { live = false; };
  }
  return ask(url, method, headers, bytes, done, failed, policy);
};
const ask = (url, method, headers, bytes, done, failed, policy) => {
  const id = faro.fetch(url, method, [...headers], bytes, (answer, reason) => (answer ? done(answer) : failed(reason)), policy);
  return () => faro.abort(id);
};
G.fetch = function fetch(input, init) {
  return new Promise((ok, no) => {
    let r;
    try { r = new Request(input, init); } catch (e) { throw e instanceof TypeError ? new TypeError(String(e.message).replace("Failed to construct 'Request'", "Failed to execute 'fetch' on 'Window'")) : e; }
    const { signal, url } = r;
    if (signal.aborted) return no(signal.reason);
    const failed = (why) => { faro.log('error', `No se ha podido cargar ${url}: ${why}`); no(new TypeError('Failed to fetch')); };
    let stop = noop, isOver = false;
    const send = (bytes) => { if (isOver) return; stop = load(url, r.method, r.headers, bytes, (a) => {
      const headers = new Headers(a.headers);
      if (a.mime && !headers.has('content-type')) headers.set('content-type', a.mime + (a.charset ? '; charset=' + a.charset : ''));
      ok(faro.newResponse({ status: a.status, statusText: a.statusText, headers, url: a.kind.startsWith('opaque') ? '' : a.url.split('#')[0], type: a.kind, redirected: a.url.split('#')[0] !== url.split('#')[0] }, [0, 101, 204, 205, 304].includes(a.status) ? null : a.body));
    }, failed, [r.mode, r.credentials, r.redirect, r.cache]); };
    const { bytes, stream } = bodies.get(r);
    // Lo que se manda por un flujo se junta antes: el servidor lo recibe entero.
    if (bytes === null && stream) then(drain(stream), send, no); else send(bytes);
    faro.onAbort(signal, () => { isOver = true; stop(); no(signal.reason); });
  });
};
faro.fetchPage = G.fetch;

// ---------------------------------------------------------------------- XMLHttpRequest

class XMLHttpRequestEventTarget extends EventTarget {}
faro.handlers(XMLHttpRequestEventTarget.prototype, ['abort', 'error', 'load', 'loadend', 'loadstart', 'progress', 'timeout']);
class XMLHttpRequestUpload extends XMLHttpRequestEventTarget {}
class XMLHttpRequest extends XMLHttpRequestEventTarget {
  #state = 0; #method; #url; #headers; #answer = null; #stop = null; #mime = null; #timer; #upload = new XMLHttpRequestUpload();
  timeout = 0; withCredentials = false; responseType = '';
  get upload() { return this.#upload; } get readyState() { return this.#state; } get status() { return this.#answer?.status ?? 0; } get statusText() { return this.#answer?.statusText ?? ''; } get responseURL() { return this.#answer?.url.split('#')[0] ?? ''; }
  open(method, url) { this.#stop?.(); const full = faro.url(String(url), faro.baseUrl())?.[0]; if (!full) faro.fail('SyntaxError', "Failed to execute 'open' on 'XMLHttpRequest': Invalid URL"); this.#method = String(method).toUpperCase(); this.#url = full; this.#headers = new Headers(); this.#answer = null; this.#to(1); }
  setRequestHeader(n, v) { if (this.#state !== 1) faro.fail('InvalidStateError', "Failed to execute 'setRequestHeader' on 'XMLHttpRequest': The object's state must be OPENED."); this.#headers.append(n, v); }
  overrideMimeType(m) { this.#mime = m; }
  #to(state) { this.#state = state; faro.fire(this, 'readystatechange'); }
  #end(name) { clearTimeout(this.#timer); this.#stop = null; this.#answer = null; this.#to(4); faro.fire(this, name, G.ProgressEvent); faro.fire(this, 'loadend', G.ProgressEvent); }
  send(data = null) {
    if (this.#state !== 1 || this.#stop) faro.fail('InvalidStateError', "Failed to execute 'send' on 'XMLHttpRequest': The object's state must be OPENED.");
    const [bytes, type] = this.#method === 'GET' || this.#method === 'HEAD' ? [null, null] : encode(data);
    if (type && !this.#headers.has('content-type')) this.#headers.set('content-type', type);
    faro.fire(this, 'loadstart', G.ProgressEvent);
    this.#stop = load(this.#url, this.#method, this.#headers, bytes, (a) => {
      clearTimeout(this.#timer); this.#stop = null; this.#answer = a; const p = { lengthComputable: true, loaded: a.body.length, total: a.body.length };
      this.#to(2); this.#to(3); faro.fire(this, 'progress', G.ProgressEvent, p); this.#to(4); faro.fire(this, 'load', G.ProgressEvent, p); faro.fire(this, 'loadend', G.ProgressEvent, p);
    }, () => this.#end('error'), ['cors', this.withCredentials ? 'include' : 'same-origin']);
    if (this.timeout) this.#timer = setTimeout(() => { this.#stop?.(); this.#end('timeout'); }, this.timeout);
  }
  abort() { if (this.#stop) { this.#stop(); this.#end('abort'); } this.#state = 0; }
  getResponseHeader(n) { return this.#answer ? new Headers(this.#answer.headers).get(n) ?? (String(n).toLowerCase() === 'content-type' ? this.#answer.mime : null) : null; }
  getAllResponseHeaders() { return this.#answer ? [...new Headers(this.#answer.headers)].map(([k, v]) => `${k}: ${v}\r\n`).join('') : ''; }
  #text() { return this.#answer ? faro.decode(this.#answer.body, this.#mime?.split('charset=')[1] ?? this.#answer.charset ?? 'utf-8') ?? '' : ''; }
  get responseText() { if (this.responseType && this.responseType !== 'text') faro.fail('InvalidStateError', "Failed to read the 'responseText' property from 'XMLHttpRequest': The value is only accessible if the object's 'responseType' is '' or 'text'."); return this.#text(); }
  get responseXML() { const m = this.#mime ?? this.#answer?.mime ?? ''; return this.#answer && (m.includes('xml') || m.includes('html')) ? new DOMParser().parseFromString(this.#text(), m.split(';')[0]) : null; }
  get response() {
    if (this.#state !== 4 || !this.#answer) return this.responseType && this.responseType !== 'text' ? null : this.#text();
    switch (this.responseType) {
      case 'json': try { return JSON.parse(this.#text()); } catch { return null; }
      case 'arraybuffer': return toArray(this.#answer.body).buffer;
      case 'blob': { const b = new Blob([], { type: this.#answer.mime ?? '' }); contents.set(b, this.#answer.body); return b; }
      case 'document': return this.responseXML;
      default: return this.#text();
    }
  }
}
faro.constants(XMLHttpRequest, { UNSENT: 0, OPENED: 1, HEADERS_RECEIVED: 2, LOADING: 3, DONE: 4 });
faro.handlers(XMLHttpRequest.prototype, ['readystatechange']);
expose(XMLHttpRequestEventTarget, XMLHttpRequestUpload, XMLHttpRequest);
