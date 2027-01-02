// `fetch`, `XMLHttpRequest`, `Blob` y las codificaciones. Los octetos van en textos en los que cada unidad es uno.
const G = globalThis, { expose } = faro;

/** Lo de un Blob o de un archivo, `{ bytes, type, name, at }`, o `undefined` si no lo es. También los de otro marco. */
const blobData = (v) => faro.peek(v, 'Blob'), blobOf = (v) => faro.need(v, 'Blob');
faro.blobData = blobData;
/** Los que devuelven una promesa dicen cuál era. */
const bytesOfThis = (v, method) => { const d = blobData(v); if (!d) throw new TypeError(`Failed to execute '${method}' on 'Blob': Illegal invocation`); return d.bytes; };
/** Los octetos de un ArrayBuffer, de una vista o de un Blob. */
const bytesOf = (v) => faro.fromArray(v) ?? blobData(v)?.bytes;
const { toArray, isBuffer } = faro;
faro.bytesOf = bytesOf;

G.btoa = function btoa(s) { return faro.btoa(String(s)) ?? faro.fail('InvalidCharacterError', "Failed to execute 'btoa' on 'Window': The string to be encoded contains characters outside of the Latin1 range."); };
G.atob = function atob(s) { return faro.atob(String(s)) ?? faro.fail('InvalidCharacterError', "Failed to execute 'atob' on 'Window': The string to be decoded is not correctly encoded."); };
class TextEncoder {
  get encoding() { return 'utf-8'; }
  encode(s = '') { return toArray(faro.encodeUtf8(String(s))); }
  encodeInto(s, to) { let read = 0, written = 0; for (const c of String(s)) { const b = faro.encodeUtf8(c); if (written + b.length > to.length) break; for (let i = 0; i < b.length; i++) to[written++] = b.charCodeAt(i); read += c.length; } return { read, written }; }
}
/** Cuántos octetos del final son de un carácter de UTF-8 al que le falta algo. */
const codeAt = Function.prototype.call.bind(String.prototype.charCodeAt);
const unfinished = (bytes) => {
  for (let i = 1; i <= Math.min(3, bytes.length); i++) {
    const c = codeAt(bytes, bytes.length - i);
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

const urls = new Map();
/** Un Blob con unos octetos que ya están en un texto. */
const newBlob = (bytes, type = '') => faro.record(Blob.prototype, 'Blob', { bytes, type, name: undefined, at: undefined });
faro.blobOf = newBlob;
class Blob {
  constructor(parts = [], o = {}) {
    let bytes = '';
    for (const p of parts) bytes += bytesOf(p) ?? faro.encodeUtf8(String(p));
    faro.store(this, 'Blob', { bytes, type: String(o?.type ?? '').toLowerCase(), name: undefined, at: undefined });
  }
  get size() { return blobOf(this).bytes.length; } get type() { return blobOf(this).type; }
  async text() { return faro.decode(bytesOfThis(this, 'text'), 'utf-8'); }
  async arrayBuffer() { return toArray(bytesOfThis(this, 'arrayBuffer')).buffer; }
  async bytes() { return toArray(bytesOfThis(this, 'bytes')); }
  slice(from, to, type = '') { return newBlob(blobOf(this).bytes.slice(from, to), String(type).toLowerCase()); }
  stream() { return streamOfBytes(blobOf(this).bytes, 65536); }
}
const fileOf = (v) => faro.need(v, 'File');
class File extends Blob {
  constructor(parts, name, o = {}) {
    if (arguments.length < 2) throw new TypeError(`Failed to construct 'File': 2 arguments required, but only ${arguments.length} present.`);
    super(parts, o);
    const own = blobOf(this);
    own.name = String(name); own.at = o?.lastModified ?? Date.now();
    faro.store(this, 'File Blob', own);
  }
  get name() { return fileOf(this).name; } get lastModified() { return fileOf(this).at; } get lastModifiedDate() { return new Date(fileOf(this).at); } get webkitRelativePath() { return fileOf(this) && ''; }
}
faro.blobUrl = (blob) => {
  const own = blobData(blob), url = `blob:${faro.origin()}/${faro.uuid()}`;
  if (!own) return null;
  // Lo de un `Worker` también lo puede usar la página, que está en otro hilo.
  if (!faro.isWorker() || !faro.shareBlob(url, own.type, own.bytes)) urls.set(url, blob);
  return url;
};
faro.forgetBlob = (url) => {
  if (urls.has(url)) { faro.blobLeaves(url); return urls.delete(url); }
  if (url.startsWith('blob:')) { faro.blobLeaves(url); faro.dropBlob(url); }
  return false;
};
faro.hook('blobSource', (url) => { const own = blobData(urls.get(faro.bareUrl(url))); return own ? { type: own.type, bytes: own.bytes } : null; });
class FileReader extends EventTarget {
  #state = 0; #result = null; #error = null;
  get error() { return this.#error; } get readyState() { return this.#state; } get result() { return this.#result; }
  #read(blob, name, how) {
    const own = blobData(blob), { ProgressEvent } = faro.Events;
    if (!own) throw new TypeError(`Failed to execute '${name}' on 'FileReader': parameter 1 is not of type 'Blob'.`);
    if (this.#state === 1) faro.fail('InvalidStateError', `Failed to execute '${name}' on 'FileReader': The object is already busy reading Blobs.`);
    this.#state = 1;
    faro.fire(this, 'loadstart', ProgressEvent);
    faro.queueTask(() => {
      if (this.#state !== 1) return;
      this.#state = 2; this.#result = how(own.bytes, own.type);
      const { length } = own.bytes, p = { lengthComputable: true, loaded: length, total: length };
      faro.fire(this, 'progress', ProgressEvent, p); faro.fire(this, 'load', ProgressEvent, p); faro.fire(this, 'loadend', ProgressEvent, p);
    });
  }
  readAsText(b, label = 'utf-8') { this.#read(b, 'readAsText', (s) => faro.decode(s, label) ?? faro.decode(s, 'utf-8')); }
  readAsDataURL(b) { this.#read(b, 'readAsDataURL', (s, type) => `data:${type || 'application/octet-stream'};base64,${faro.btoa(s)}`); }
  readAsArrayBuffer(b) { this.#read(b, 'readAsArrayBuffer', (s) => toArray(s).buffer); } readAsBinaryString(b) { this.#read(b, 'readAsBinaryString', (s) => s); }
  abort() { this.#state = 2; this.#result = null; faro.fire(this, 'abort', faro.Events.ProgressEvent); }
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
      list[list.length] = faro.fromArray(value);
      // Un flujo que siempre tiene algo no debe llenar la pila.
      faro.queueMicrotask(step);
    },
    close() { release(r, ''); d.ok(list.length === 1 ? list[0] : faro.glue(list)); }, error: fail,
  });
  step();
  return d.promise;
};

// ---------------------------------------------------------------------- las respuestas, según llegan

// `fetch` contesta en cuanto hay cabeceras, y el contenido va llegando después. `clone` lo reparte: cada copia es una rama, que guarda los trozos hasta
// que se los piden. Cuando no queda ninguna rama que quiera más, se corta la descarga.
const newInflow = (stop, leave) => ({ branches: new Set(), stop, leave });
const newBranch = (inflow, from) => {
  const b = { inflow, pieces: from ? from.pieces.slice() : [], isOver: !!from?.isOver, failure: from?.failure ?? null, changed: noop };
  inflow.branches.add(b);
  return b;
};
const leaveBranch = (b) => { const { branches, stop, leave } = b.inflow; b.changed = noop; branches.delete(b); if (!branches.size) { stop(); leave(); } };
/** Reparte otro trozo, el final o las dos cosas. Si es que se ha cortado, `failure` hace el error, que es distinto según cómo se lea. */
const pour = (inflow, piece, isOver, failure = null) => {
  inflow.branches.forEach((b) => {
    if (failure) { b.failure = failure; b.pieces = []; } else if (piece) b.pieces[b.pieces.length] = piece;
    b.isOver ||= isOver;
    b.changed();
  });
};
/** Todo lo que traiga una rama, cuando haya acabado de llegar. */
const gather = (b) => {
  const d = defer();
  b.changed = () => {
    if (!b.isOver) return;
    leaveBranch(b);
    if (b.failure) d.no(b.failure('Failed to fetch')); else d.ok(b.pieces.length === 1 ? b.pieces[0] : faro.glue(b.pieces));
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
    if (isAsked && b.pieces.length) { isAsked = false; enqueueBytes(s.controller, readView(toArray(faro.shift(b.pieces)))); }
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
const { call } = Function.prototype, lower = call.bind(String.prototype.toLowerCase), cut = call.bind(String.prototype.slice);
/** Un texto en el que cada letra es un octeto (Web IDL, `ByteString`). */
const byteString = (v, what) => {
  if (typeof v === 'symbol') throw new TypeError(`${what}Cannot convert a Symbol value to a string`);
  v = String(v);
  for (let i = 0; i < v.length; i++) if (codeAt(v, i) > 255) throw new TypeError(`${what}String contains non ISO-8859-1 code point.`);
  return v;
};
/** El valor de una cabecera, sin los espacios de los lados. Los demás blancos son parte de él. */
const trimmed = (v) => {
  const isSpace = (c) => c === 32 || c === 9 || c === 10 || c === 13;
  let from = 0, to = v.length;
  while (from < to && isSpace(codeAt(v, from))) from++;
  while (to > from && isSpace(codeAt(v, to - 1))) to--;
  return cut(v, from, to);
};
const isHeaderValue = (v) => { for (let i = 0; i < v.length; i++) { const c = codeAt(v, i); if (c === 0 || c === 10 || c === 13) return false; } return true; };
const needs = (args, count, what) => { if (args.length < count) throw new TypeError(`${what}${count} argument${count > 1 ? 's' : ''} required, but only ${args.length} present.`); };
const onHeaders = (method) => `Failed to execute '${method}' on 'Headers': `;
/** Las parejas de lo que se da para hacer unas cabeceras (Fetch, `HeadersInit`), en octetos pero sin mirar si valen. `where` es de dónde se ha leído. */
const givenHeaders = (init, what, where = '') => {
  const out = new List(), from = what + where, add = (n, v) => { out.push([byteString(n, from), byteString(v, from)]); };
  if (init === null || (typeof init !== 'object' && typeof init !== 'function')) throw new TypeError(`${from}The provided value is not of type '(record<ByteString, ByteString> or sequence<sequence<ByteString>>)'.`);
  const each = init[Symbol.iterator];
  if (each === undefined || each === null) { const names = Object.keys(init); for (let i = 0; i < names.length; i++) add(names[i], init[names[i]]); return out; }
  for (const pair of init) {
    if (pair === null || typeof pair !== 'object' || typeof pair[Symbol.iterator] !== 'function') throw new TypeError(`${from}The provided value cannot be converted to a sequence.`);
    const [name, value, ...more] = pair;
    if (value === undefined || more.length) throw new TypeError(`${what}Invalid value`);
    add(name, value);
  }
  return out;
};
/** Unas cabeceras con esa guarda y con lo que se da. */
let guarded;
/** Otras iguales, con la misma guarda o con otra. */
let copyHeaders;
/** Pone de qué tipo es el cuerpo, si no lo ha dicho la página. */
let giveType;
/** Lo que vale una, por su nombre en minúsculas, y añadir otra que ya se sabe que vale. */
let headerOf, addHeader;
class Headers {
  /** Por su nombre en minúsculas, lo que vale cada una. Si se han puesto varias, juntas. */
  #map = new Map();
  /** Las `Set-Cookie`, que al recorrerlas van de una en una. */
  #cookies = new List();
  /** Lo que se puede poner (Fetch §5.1): todo (''), lo de una petición ('request', o 'simple' si no pide permiso), lo de una respuesta ('response') o nada ('fixed'). */
  #guard = '';
  /** Las parejas en orden, mientras no cambie nada. */
  #sorted = null;
  static {
    /** Las que trae una respuesta, que no hay que mirar si están bien. */
    faro.headersOf = (list, type = '') => {
      const h = new Headers();
      for (let i = 0; i < list.length; i++) h.#add(lower(list[i][0]), list[i][1]);
      if (type && !h.#map.has('content-type')) h.#add('content-type', type);
      h.#guard = 'fixed';
      return h;
    };
    /** En orden, como salen al recorrerlas. */
    faro.pairsOf = (h) => h.#pairs();
    guarded = (guard, given, what) => { const h = new Headers(); h.#guard = guard; h.#fill(given, what); return h; };
    copyHeaders = (from, guard = from.#guard) => { const h = new Headers(), all = from.#pairs(); h.#guard = guard === 'fixed' ? '' : guard; h.#fill(all, ''); h.#guard = guard; return h; };
    giveType = (h, type) => { if (type && !h.#map.has('content-type')) h.#put('', 'content-type', type, true); };
    headerOf = (h, name) => h.#map.get(name) ?? null;
    addHeader = (h, name, value) => h.#add(lower(name), value);
    faro.pairs(this, (o) => (o !== null && typeof o === 'object' && #map in o ? o.#pairs() : undefined));
  }
  constructor(init) { if (init !== undefined) { const what = "Failed to construct 'Headers': "; this.#fill(givenHeaders(init, what), what); } }
  #pairs() {
    if (this.#sorted) return this.#sorted;
    const names = new List(), out = new List();
    this.#map.forEach((v, n) => { names.push(n); });
    names.sort();
    for (let i = 0; i < names.length; i++) {
      const n = names[i];
      if (n === 'set-cookie') for (let j = 0; j < this.#cookies.length; j++) out.push([n, this.#cookies[j]]);
      else out.push([n, this.#map.get(n)]);
    }
    return (this.#sorted = out);
  }
  #fill(pairs, what) { for (let i = 0; i < pairs.length; i++) this.#put(what, pairs[i][0], pairs[i][1], false); }
  #add(name, value) {
    const old = this.#map.get(name);
    this.#map.set(name, old === undefined ? value : `${old}, ${value}`);
    if (name === 'set-cookie') this.#cookies.push(value);
    this.#sorted = null;
  }
  #drop(name) { this.#map.delete(name); if (name === 'set-cookie') this.#cookies = new List(); this.#sorted = null; }
  #put(what, name, value, isWhole) {
    value = trimmed(value);
    if (!isToken(name)) throw new TypeError(`${what}Invalid name`);
    if (!isHeaderValue(value)) throw new TypeError(`${what}Invalid value`);
    const guard = this.#guard;
    if (guard === 'fixed') throw new TypeError(`${what}Headers are immutable`);
    name = lower(name);
    if (guard === 'response' && (name === 'set-cookie' || name === 'set-cookie2')) return;
    if (guard === 'request' || guard === 'simple') {
      const old = isWhole ? undefined : this.#map.get(name);
      if (!faro.mayAsk(name, old === undefined ? value : `${old}, ${value}`, guard === 'simple')) return;
    }
    if (isWhole) this.#drop(name);
    this.#add(name, value);
  }
  static #name(args, method) {
    const what = onHeaders(method);
    needs(args, 1, what);
    const name = byteString(args[0], what);
    if (!isToken(name)) throw new TypeError(`${what}Invalid name`);
    return lower(name);
  }
  append(name, value) { const what = onHeaders('append'); needs(arguments, 2, what); this.#put(what, byteString(name, what), byteString(value, what), false); }
  set(name, value) { const what = onHeaders('set'); needs(arguments, 2, what); this.#put(what, byteString(name, what), byteString(value, what), true); }
  delete(name) { name = Headers.#name(arguments, 'delete'); if (this.#guard === 'fixed') throw new TypeError(`${onHeaders('delete')}Headers are immutable`); this.#drop(name); }
  get(name) { return this.#map.get(Headers.#name(arguments, 'get')) ?? null; }
  has(name) { return this.#map.has(Headers.#name(arguments, 'has')); }
  getSetCookie() { const out = []; for (let i = 0; i < this.#cookies.length; i++) out[i] = this.#cookies[i]; return out; }
}

/** Cualquier cosa que se pueda mandar, como octetos y con su tipo. */
const encode = (v) => {
  if (v == null) return [null, null];
  const blob = blobData(v);
  if (blob) return [blob.bytes, blob.type || null];
  if (isBuffer(v)) return [bytesOf(v), null];
  if (faro.isForm(v)) return faro.multipart([...v]);
  if (faro.isQuery(v)) return [faro.encodeUtf8(String(v)), 'application/x-www-form-urlencoded;charset=UTF-8'];
  return [faro.encodeUtf8(String(v)), 'text/plain;charset=UTF-8'];
};
// Cada cuerpo lleva sus octetos, si ya se tienen, o la rama por la que llegan; y el flujo por el que salen, si alguien lo ha pedido o si ha venido
// así: `{ bytes, branch, stream, isUsed }`.
const NONE = { bytes: null, branch: null, stream: null, isUsed: false };
const isUsed = (b) => b.isUsed || !!(b.stream && streamOf(b.stream).isDisturbed), isLocked = (b) => !!b.stream?.locked;
/** Lo de una petición o de una respuesta: lo que enseñan sus propiedades, y su cuerpo en `own`. */
const partsOf = (o) => faro.peek(o, 'Response') ?? faro.peek(o, 'Request');
/** Los octetos de un cuerpo, que desde ahora está gastado. */
const take = (o, name) => {
  const b = partsOf(o)?.own, what = `Failed to execute '${name}' on '${faro.peek(o, 'Request') || Request.prototype.isPrototypeOf(o) ? 'Request' : 'Response'}': `;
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
const split = (b, name) => {
  if (isUsed(b) || isLocked(b)) throw new TypeError(`Failed to execute 'clone' on '${name}': ${name} body is already used`);
  if (b.branch) return { ...NONE, branch: newBranch(b.branch.inflow, b.branch) };
  if (b.bytes !== null || !b.stream) return { ...NONE, bytes: b.bytes };
  const [one, two] = tee(streamOf(b.stream), '', true).map(wrapStream);
  b.stream = one;
  return { ...NONE, stream: two };
};
/** Los octetos de un cuerpo que se va a guardar, o `null` si no tiene. */
faro.takeBody = (o) => { const b = partsOf(o).own; return b.bytes === null && !b.branch && !b.stream ? null : take(o, 'put'); };
const parseForm = (type, bytes) => {
  const f = new FormData();
  if (type.startsWith('application/x-www-form-urlencoded')) { for (const [k, v] of faro.parseQuery(faro.decode(bytes, 'utf-8'))) f.append(k, v); return f; }
  const line = type.split('boundary=')[1]?.split('"').join('');
  if (!line) throw new TypeError('Failed to fetch');
  for (const part of bytes.split('--' + line).slice(1, -1)) {
    const at = part.indexOf('\r\n\r\n'), head = part.slice(0, at), own = (n) => { const i = head.indexOf(` ${n}="`); return i < 0 ? null : head.slice(i + n.length + 3, head.indexOf('"', i + n.length + 3)); }, content = part.slice(at + 4, -2), file = own('filename');
    if (file === null) f.append(own('name'), faro.decode(content, 'utf-8')); else { const b = new File([], file); blobOf(b).bytes = content; f.append(own('name'), b); }
  }
  return f;
};
const typeOf = (o) => headerOf(partsOf(o).headers, 'content-type') ?? '';
const bodyOf = (o) => partsOf(o)?.own ?? faro.need(o, 'Response');
const body = {
  get bodyUsed() { return isUsed(bodyOf(this)); },
  get body() {
    const b = bodyOf(this);
    if (b.stream || (b.bytes === null && !b.branch)) return b.stream;
    b.stream = b.branch ? streamOfBranch(b.branch) : streamOfBytes(b.bytes);
    if (b.isUsed) spend(streamOf(b.stream));
    return b.stream;
  },
  async arrayBuffer() { return toArray(await take(this, 'arrayBuffer')).buffer; }, async bytes() { return toArray(await take(this, 'bytes')); },
  async blob() { const bytes = await take(this, 'blob'); return newBlob(bytes, typeOf(this).toLowerCase()); },
  async text() { return faro.decode(await take(this, 'text'), 'utf-8'); }, async json() { return JSON.parse(faro.decode(await take(this, 'json'), 'utf-8')); },
  async formData() { return parseForm(typeOf(this), await take(this, 'formData')); },
};
/** Las palabras que se entienden en cada opción de una petición, y cómo se llama su tipo. */
const CHOICES = {
  mode: ['RequestMode', 'same-origin', 'no-cors', 'cors', 'navigate'], credentials: ['RequestCredentials', 'omit', 'same-origin', 'include'],
  cache: ['RequestCache', 'default', 'no-store', 'reload', 'no-cache', 'force-cache', 'only-if-cached'], redirect: ['RequestRedirect', 'follow', 'error', 'manual'],
  referrerPolicy: ['ReferrerPolicy', '', 'no-referrer', 'no-referrer-when-downgrade', 'same-origin', 'origin', 'strict-origin', 'origin-when-cross-origin', 'strict-origin-when-cross-origin', 'unsafe-url'],
  priority: ['FetchPriority', 'high', 'low', 'auto'], duplex: ['RequestDuplex', 'half'],
};
class Request {
  constructor(input, init = {}) {
    const from = faro.peek(input, 'Request'), url = from ? from.url : faro.url(String(input), faro.baseUrl())?.[0], what = "Failed to construct 'Request': ";
    init ??= {};
    if (!url) throw new TypeError(`${what}Failed to parse URL from ${input}`);
    const choose = (name, other) => { const v = init[name], all = CHOICES[name]; return v === undefined ? other : faro.oneOf(v, all.slice(1), all[0], `${what}Failed to read the '${name}' property from 'RequestInit': `); };
    const given = init.headers === undefined ? null : givenHeaders(init.headers, what, "Failed to read the 'headers' property from 'RequestInit': ");
    const mode = choose('mode', from?.mode ?? 'cors'), credentials = choose('credentials', from?.credentials ?? 'same-origin'), cache = choose('cache', from?.cache ?? 'default'), redirect = choose('redirect', from?.redirect ?? 'follow'), referrerPolicy = choose('referrerPolicy', from?.referrerPolicy ?? '');
    choose('priority'); choose('duplex');
    if (init.mode === 'navigate') throw new TypeError(`${what}Cannot construct a Request with a RequestInit whose mode member is set as 'navigate'.`);
    if (cache === 'only-if-cached' && mode !== 'same-origin') throw new TypeError(`${what}'only-if-cached' can be set only with 'same-origin' mode`);
    let method = String(init.method ?? from?.method ?? 'GET');
    const upper = method.toUpperCase();
    if (!isToken(method)) throw new TypeError(`${what}'${method}' is not a valid HTTP method.`);
    if (['CONNECT', 'TRACE', 'TRACK'].includes(upper)) throw new TypeError(`${what}'${method}' HTTP method is unsupported.`);
    if (['DELETE', 'GET', 'HEAD', 'OPTIONS', 'POST', 'PUT'].includes(upper)) method = upper;
    if (mode === 'no-cors' && !['GET', 'HEAD', 'POST'].includes(method)) throw new TypeError(`${what}'${method}' is unsupported in no-cors mode.`);
    const guard = mode === 'no-cors' ? 'simple' : 'request', headers = given || !from ? guarded(guard, given ?? [], what) : copyHeaders(from.headers, guard);
    const old = from ? from.own : NONE, isNew = init.body !== undefined && init.body !== null, own = isNew ? streamOf(init.body) : null;
    if ((isNew || old.bytes !== null || old.stream) && (method === 'GET' || method === 'HEAD')) throw new TypeError(`${what}Request with GET/HEAD method cannot have body.`);
    if (!isNew && (isUsed(old) || isLocked(old))) throw new TypeError(`${what}Cannot construct a Request with a Request object that has already been used.`);
    if (own && init.duplex === undefined) throw new TypeError(`${what}The \`duplex\` member must be specified for a request with a streaming body`);
    if (own && (own.reader || own.isDisturbed)) throw new TypeError(`${what}Response body object should not be disturbed or locked`);
    const [bytes, type] = isNew ? own ? [null, null] : encode(init.body) : [old.bytes, null];
    giveType(headers, type);
    const signal = init.signal ?? from?.signal ?? new AbortController().signal;
    if (!faro.signalOf(signal)) throw new TypeError(`${what}Failed to read the 'signal' property from 'RequestInit': Failed to convert value to 'AbortSignal'.`);
    const body = { bytes, branch: null, stream: own ? init.body : bytes === null ? old.stream : null, isUsed: false };
    // El cuerpo se muda: el de antes queda gastado.
    if (!isNew && (old.bytes !== null || old.stream)) from.own = { bytes: '', branch: null, stream: null, isUsed: true };
    faro.store(this, 'Request', { own: body, url, method, headers, signal, mode, credentials, cache, redirect, referrer: init.referrer ?? from?.referrer ?? 'about:client', referrerPolicy, integrity: init.integrity ?? from?.integrity ?? '', keepalive: !!(init.keepalive ?? from?.keepalive), destination: '' });
  }
  static { for (const k of ['url', 'method', 'headers', 'signal', 'mode', 'credentials', 'cache', 'redirect', 'referrer', 'referrerPolicy', 'integrity', 'keepalive', 'destination']) Object.defineProperty(this.prototype, k, { get() { return faro.need(this, 'Request')[k]; }, configurable: true, enumerable: true }); }
  get duplex() { return 'half'; }
  clone() { const o = faro.need(this, 'Request'), own = split(o.own, 'Request'), r = new Request(o.url, o); faro.need(r, 'Request').own = own; return r; }
}
/** Una respuesta de la que ya se tiene el principio. */
let arriving;
class Response {
  constructor(b = null, init = {}) {
    const what = "Failed to construct 'Response': ", from = b ? streamOf(b) : null;
    if (from && (from.reader || from.isDisturbed)) throw new TypeError(`${what}Response body object should not be disturbed or locked`);
    const [bytes, type] = from ? [null, null] : encode(b), status = init?.status ?? 200, headers = guarded('response', init?.headers === undefined ? [] : givenHeaders(init.headers, what, "Failed to read the 'headers' property from 'ResponseInit': "), what);
    if (status < 200 || status > 599) throw new RangeError(`Failed to construct 'Response': The status provided (${status}) is outside the range [200, 599].`);
    if (b !== null && b !== undefined && [204, 205, 304].includes(status)) throw new TypeError(`${what}Response with null body status cannot have body`);
    giveType(headers, type);
    faro.store(this, 'Response', { own: { bytes, branch: null, stream: from ? b : null, isUsed: false }, status, statusText: String(init?.statusText ?? ''), headers, url: '', type: 'default', redirected: false });
  }
  static #from({ status = 200, statusText = '', headers = faro.headersOf([]), url = '', type = 'default', redirected = false }, bytes, own = { ...NONE, bytes }) {
    return faro.record(Response.prototype, 'Response', { own, status, statusText, headers, url, type, redirected });
  }
  static { faro.newResponse = (o, bytes) => Response.#from(o, bytes); arriving = (o, branch) => Response.#from(o, null, { ...NONE, branch }); }
  static { for (const k of ['status', 'statusText', 'headers', 'url', 'type', 'redirected']) Object.defineProperty(this.prototype, k, { get() { return faro.need(this, 'Response')[k]; }, configurable: true, enumerable: true }); }
  get ok() { return this.status >= 200 && this.status < 300; }
  clone() { const o = faro.need(this, 'Response'), own = split(o.own, 'Response'); return Response.#from({ ...o, headers: copyHeaders(o.headers) }, null, own); }
  static error() { return Response.#from({ type: 'error', status: 0 }, null); }
  static json(v, init = {}) { const headers = guarded('response', init?.headers === undefined ? [] : givenHeaders(init.headers, "Failed to execute 'json' on 'Response': "), "Failed to execute 'json' on 'Response': "); giveType(headers, 'application/json'); return new Response(JSON.stringify(v), { status: init?.status, statusText: init?.statusText, headers }); }
  static redirect(url, status = 302) { return Response.#from({ status, headers: faro.headersOf([['location', faro.url(String(url), faro.baseUrl())[0]]]) }, null); }
}
for (const c of [Request, Response]) faro.mixin(c.prototype, body);
expose(Headers, Request, Response);

/**
 * Pide algo y llama a `hear(head, piece, isLast, why)` según llega: el principio de la respuesta, que solo viene la primera vez, más contenido, si ya no
 * hay más y, si se ha cortado, el motivo. Puede venir todo junto. Devuelve cómo dejarlo a medias.
 */
const load = (url, method, headers, bytes, hear, policy = []) => {
  if (url.startsWith('blob:')) {
    const blob = blobData(urls.get(faro.bareUrl(url))) ?? faro.blobSource(url);
    if (!blob && faro.isWorker()) return ask(url, method, headers, bytes, hear, policy);
    let live = true;
    faro.queueTask(() => {
      if (!live) return;
      if (blob) hear({ url, status: 200, statusText: 'OK', kind: 'basic', mime: blob.type, charset: null, headers: [['content-type', blob.type], ['content-length', String(blob.bytes.length)]], length: blob.bytes.length }, blob.bytes, true);
      else hear(null, '', true, 'no existe');
    });
    return () => { live = false; };
  }
  return ask(url, method, headers, bytes, hear, policy);
};
const ask = (url, method, headers, bytes, hear, policy) => { const id = faro.fetch(url, method, faro.pairsOf(headers), bytes, hear, policy); return () => faro.abort(id); };
G.fetch = function fetch(input, init) {
  return new Promise((ok, no) => {
    let r;
    try { r = new Request(input, init); } catch (e) { throw e instanceof TypeError ? new TypeError(String(e.message).replace("Failed to construct 'Request'", "Failed to execute 'fetch' on 'Window'")) : e; }
    const { signal, url, method, headers, mode, credentials, redirect, cache, own: { bytes, stream } } = partsOf(r), state = faro.signalOf(signal);
    if (state.isAborted) return no(state.reason);
    let stop = noop, isOver = false, arrived = null;
    const leave = faro.onAbort(signal, () => {
      isOver = true; stop(); no(state.reason);
      // Lo que nadie haya leído todavía también se pierde.
      const inflow = arrived?.deref();
      if (inflow) pour(inflow, '', true, () => state.reason);
    });
    const send = (bytes) => {
      if (isOver) return;
      let inflow = null;
      stop = load(url, method, headers, bytes, (a, piece, isLast, why) => {
        if (why !== undefined) faro.log('error', `No se ha podido cargar ${url}: ${why}`);
        if (a) {
          const { status } = a, hasBody = status !== 0 && status !== 101 && status !== 204 && status !== 205 && status !== 304;
          // La señal puede durar más que la respuesta: que no la guarde.
          if (hasBody) { inflow = newInflow(stop, leave); arrived = new WeakRef(inflow); } else leave();
          ok(arriving(headOf(a, url), hasBody ? newBranch(inflow) : null));
        }
        if (inflow) pour(inflow, piece, isLast, why === undefined ? null : (text) => new TypeError(text));
        else if (why !== undefined) { leave(); no(new TypeError('Failed to fetch')); }
      }, [mode, credentials, redirect, cache]);
    };
    // Lo que se manda por un flujo se junta antes: el servidor lo recibe entero.
    if (bytes === null && stream) then(drain(stream), send, no); else send(bytes);
  });
};
/** Lo que se sabe de una respuesta por su principio, si se pidió esa dirección. */
const headOf = (a, asked) => {
  const headers = faro.headersOf(a.headers, a.mime && a.mime + (a.charset ? '; charset=' + a.charset : '')), url = faro.bareUrl(a.url);
  return { status: a.status, statusText: a.statusText, headers, url: a.kind === 'opaque' || a.kind === 'opaqueredirect' ? '' : url, type: a.kind, redirected: url !== faro.bareUrl(asked) };
};
faro.fetchPage = G.fetch;

// ---------------------------------------------------------------------- XMLHttpRequest

class XMLHttpRequestEventTarget extends EventTarget {}
faro.handlers(XMLHttpRequestEventTarget.prototype, ['abort', 'error', 'load', 'loadend', 'loadstart', 'progress', 'timeout']);
class XMLHttpRequestUpload extends XMLHttpRequestEventTarget {}
class XMLHttpRequest extends XMLHttpRequestEventTarget {
  #state = 0; #method; #url; #headers; #answer = null; #stop = null; #mime = null; #timer = 0; #upload = null;
  /** Cambia al empezar una petición y al dejarla: así se sabe si lo que llega es de la que está en marcha. */
  #turn = 0;
  /** Lo que ha llegado, cuántos octetos son y de cuántos se ha avisado. Mientras corra `#pause` no se avisa de más. */
  #pieces = new List(); #loaded = 0; #told = 0; #pause = 0;
  /** Los trozos que ya se han pasado a texto, ese texto y los octetos de un carácter al que le falta algo. */
  #read = 0; #text = ''; #rest = '';
  /** Lo que da `response`, que es siempre lo mismo. */
  #made = null;
  #timeout = 0; #withCredentials = false; #type = '';
  get timeout() { return this.#timeout; } set timeout(v) { this.#timeout = v >>> 0; }
  get withCredentials() { return this.#withCredentials; }
  set withCredentials(v) {
    if (this.#state > 1 || this.#stop) faro.fail('InvalidStateError', "Failed to set the 'withCredentials' property on 'XMLHttpRequest': The value may only be set if the object's state is UNSENT or OPENED.");
    this.#withCredentials = !!v;
  }
  get responseType() { return this.#type; }
  set responseType(v) {
    v = String(v);
    if (this.#state > 2) faro.fail('InvalidStateError', "Failed to set the 'responseType' property on 'XMLHttpRequest': The response type cannot be set if the object's state is LOADING or DONE.");
    if (['', 'arraybuffer', 'blob', 'document', 'json', 'text'].includes(v)) this.#type = v;
  }
  get upload() { return (this.#upload ??= new XMLHttpRequestUpload()); } get readyState() { return this.#state; } get status() { return this.#answer?.status ?? 0; } get statusText() { return this.#answer?.statusText ?? ''; } get responseURL() { return (this.#answer ? faro.bareUrl(this.#answer.url) : ''); }
  open(method, url) { const full = faro.url(String(url), faro.baseUrl())?.[0]; if (!full) faro.fail('SyntaxError', "Failed to execute 'open' on 'XMLHttpRequest': Invalid URL"); this.#quit(); this.#method = String(method).toUpperCase(); this.#url = full; this.#headers = guarded('request', [], ''); this.#to(1); }
  setRequestHeader(name, value) {
    const what = "Failed to execute 'setRequestHeader' on 'XMLHttpRequest': ";
    needs(arguments, 2, what);
    name = byteString(name, what); value = trimmed(byteString(value, what));
    if (this.#state !== 1 || this.#stop) faro.fail('InvalidStateError', `${what}The object's state must be OPENED.`);
    if (!isToken(name)) faro.fail('SyntaxError', `${what}'${name}' is not a valid HTTP header field name.`);
    if (!isHeaderValue(value)) faro.fail('SyntaxError', `${what}'${value}' is not a valid HTTP header field value.`);
    if (!faro.mayAsk(name, value, false)) faro.log('error', `Refused to set unsafe header "${name}"`); else addHeader(this.#headers, name, value);
  }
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
    this.#turn++; this.#answer = this.#made = null; this.#pieces = new List(); this.#text = this.#rest = '';
    this.#loaded = this.#told = this.#read = 0;
  }
  #end(name) { this.#quit(); this.#to(4); faro.fire(this, name, faro.Events.ProgressEvent); faro.fire(this, 'loadend', faro.Events.ProgressEvent); }
  send(data = null) {
    if (this.#state !== 1 || this.#stop) faro.fail('InvalidStateError', "Failed to execute 'send' on 'XMLHttpRequest': The object's state must be OPENED.");
    const [bytes, type] = this.#method === 'GET' || this.#method === 'HEAD' ? [null, null] : encode(data), turn = ++this.#turn;
    giveType(this.#headers, type);
    this.#stop = noop;
    faro.fire(this, 'loadstart', faro.Events.ProgressEvent);
    if (this.#turn !== turn) return;
    this.#stop = load(this.#url, this.#method, this.#headers, bytes, (a, piece, isLast, why) => this.#hear(turn, a, piece, isLast, why), ['cors', this.#withCredentials ? 'include' : 'same-origin']);
    if (this.#timeout) this.#timer = faro.setTimer(() => this.#end('timeout'), this.#timeout, false, []);
  }
  /** Atiende lo que llega. Cualquier aviso puede dejar la petición o empezar otra, y entonces lo demás ya no hay que contarlo. */
  #hear(turn, a, piece, isLast, why) {
    if (a) { this.#answer = a; this.#to(2); }
    if (this.#turn !== turn) return;
    if (why !== undefined) { this.#end('error'); return; }
    if (piece) { this.#pieces[this.#pieces.length] = piece; this.#loaded += piece.length; }
    if (!this.#pause) this.#tell(turn);
    else if (isLast && this.#told !== this.#loaded) faro.fire(this, 'progress', faro.Events.ProgressEvent, this.#progress());
    if (!isLast || this.#turn !== turn) return;
    const p = this.#progress();
    this.#settle();
    this.#to(4);
    if (this.#turn !== turn) return;
    faro.fire(this, 'load', faro.Events.ProgressEvent, p); faro.fire(this, 'loadend', faro.Events.ProgressEvent, p);
  }
  #progress() { const { length } = this.#answer, isKnown = length > 0 && this.#loaded <= length; return { lengthComputable: isKnown, loaded: this.#loaded, total: isKnown ? length : 0 }; }
  /** Avisa de lo que ha llegado, si hay algo nuevo, y no deja que se vuelva a avisar hasta dentro de un rato. */
  #tell(turn) {
    if (this.#told === this.#loaded) return;
    this.#told = this.#loaded;
    this.#pause = faro.setTimer(() => { this.#pause = 0; this.#tell(turn); }, 50, false, []);
    this.#to(3);
    if (this.#turn === turn) faro.fire(this, 'progress', faro.Events.ProgressEvent, this.#progress());
  }
  abort() { if (this.#stop) this.#end('abort'); if (this.#state === 4) { this.#quit(); this.#state = 0; } }
  getResponseHeader(name) { name = lower(String(name)); return this.#answer ? headerOf(faro.headersOf(this.#answer.headers), name) ?? (name === 'content-type' ? this.#answer.mime : null) : null; }
  getAllResponseHeaders() { let out = ''; if (this.#answer) { const all = faro.pairsOf(faro.headersOf(this.#answer.headers)); for (let i = 0; i < all.length; i++) out += `${all[i][0]}: ${all[i][1]}\r\n`; } return out; }
  #bytes() { return this.#pieces.length === 1 ? this.#pieces[0] : faro.glue(this.#pieces); }
  /** El texto de lo que ha llegado. El carácter que esté a medias no sale hasta tenerlo entero. */
  #decode() {
    if (!this.#answer) return '';
    const label = faro.encoding(this.#mime?.split('charset=')[1] ?? this.#answer.charset ?? 'utf-8') ?? 'utf-8', isLast = this.#state === 4;
    if (this.#read === this.#pieces.length && !(isLast && this.#rest)) return this.#text;
    if (label !== 'utf-8') this.#text = faro.decode(this.#bytes(), label);
    else {
      const bytes = this.#rest + this.#pieces.slice(this.#read).join(''), whole = bytes.length - (isLast ? 0 : unfinished(bytes));
      // La marca de orden solo lo es al principio.
      this.#text += faro.decode(cut(bytes, 0, whole), label, this.#text !== '');
      this.#rest = cut(bytes, whole);
    }
    this.#read = this.#pieces.length;
    return this.#text;
  }
  get responseText() { if (this.#type && this.#type !== 'text') faro.fail('InvalidStateError', "Failed to read the 'responseText' property from 'XMLHttpRequest': The value is only accessible if the object's 'responseType' is '' or 'text'."); return this.#decode(); }
  get responseXML() { const m = this.#mime ?? this.#answer?.mime ?? ''; return this.#state === 4 && this.#answer && (m.includes('xml') || m.includes('html')) ? new DOMParser().parseFromString(this.#decode(), m.split(';')[0]) : null; }
  get response() {
    if (!this.#type || this.#type === 'text') return this.#decode();
    if (this.#state !== 4 || !this.#answer) return null;
    switch (this.#type) {
      case 'json': try { return JSON.parse(this.#decode()); } catch { return null; }
      case 'arraybuffer': return (this.#made ??= toArray(this.#bytes()).buffer);
      case 'blob': return (this.#made ??= newBlob(this.#bytes(), this.#answer.mime ?? ''));
      case 'document': return (this.#made ??= this.responseXML);
      default: return this.#decode();
    }
  }
}
faro.constants(XMLHttpRequest, { UNSENT: 0, OPENED: 1, HEADERS_RECEIVED: 2, LOADING: 3, DONE: 4 });
faro.handlers(XMLHttpRequest.prototype, ['readystatechange']);
expose(XMLHttpRequestEventTarget, XMLHttpRequestUpload, XMLHttpRequest);
