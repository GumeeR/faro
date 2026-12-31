// Flujos (WHATWG Streams): `ReadableStream`, sus lectores y sus controladores. Sigue la norma paso a paso, y los nombres de los comentarios son los
// suyos. Lo de escribir está en `writable.js` y lo que une unos con otros, en `pipes.js`.
//
// Cada objeto que ve la página guarda en `#s` un objeto corriente con su estado, que es con lo que se trabaja: la página no puede llegar a él, y lo
// que cambie en los prototipos no afecta a lo de dentro.
const G = globalThis, { expose } = faro, P = Promise;
const { call } = Function.prototype, then = call.bind(P.prototype.then), noop = () => {};
const bufferOf = (C, name) => call.bind(Object.getOwnPropertyDescriptor(C.prototype, name).get);
const moveBuffer = call.bind(ArrayBuffer.prototype.transfer), sliceBuffer = call.bind(ArrayBuffer.prototype.slice), isDetached = bufferOf(ArrayBuffer, 'detached'), sizeOf = bufferOf(ArrayBuffer, 'byteLength');
const Typed = Object.getPrototypeOf(Uint8Array), viewName = bufferOf(Typed, Symbol.toStringTag), setBytes = call.bind(Typed.prototype.set);
const parts = { buffer: bufferOf(Typed, 'buffer'), byteOffset: bufferOf(Typed, 'byteOffset'), byteLength: bufferOf(Typed, 'byteLength') };
const partsOfData = { buffer: bufferOf(DataView, 'buffer'), byteOffset: bufferOf(DataView, 'byteOffset'), byteLength: bufferOf(DataView, 'byteLength') };
const VIEWS = Object.fromEntries([Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, BigInt64Array, BigUint64Array, Float32Array, Float64Array, G.Float16Array].filter(Boolean).map((C) => [C.name, C]));
/** Lo que hace falta saber de una vista. `each` es lo que mide cada elemento. */
const readView = (v) => {
  const name = viewName(v), from = name ? parts : partsOfData, C = name ? VIEWS[name] : DataView;
  return { C, buffer: from.buffer(v), offset: from.byteOffset(v), size: from.byteLength(v), each: name ? C.BYTES_PER_ELEMENT : 1 };
};
faro.isBytes = (v) => ArrayBuffer.isView(v) && viewName(v) === 'Uint8Array';
const bytesAt = (buffer, offset, size) => new Uint8Array(buffer, offset, size);

/** Una promesa con sus mandos. */
const defer = () => { const d = { isPending: true }; d.promise = new P((ok, no) => { d.ok = (v) => { d.isPending = false; ok(v); }; d.no = (e) => { d.isPending = false; no(e); }; }); return d; };
/** Lo que ya es una promesa se queda como está: no tarda más. */
const resolved = P.resolve.bind(P), rejected = (e) => new P((_, no) => no(e));
/** Nadie tiene que hacerse cargo de su fallo. */
const quiet = (p) => { then(p, undefined, noop); return p; };
/** Una cola que no se mueve entera cada vez que se saca algo. */
const newQueue = () => {
  let list = [], head = 0;
  return {
    get length() { return list.length - head; }, get first() { return list[head]; }, get last() { return list[list.length - 1]; }, push(v) { list[list.length] = v; },
    shift() { const v = list[head]; list[head++] = undefined; if (head > 512 && head * 2 > list.length) { list = list.slice(head); head = 0; } else if (head === list.length) { list = []; head = 0; } return v; },
    clear() { const old = list.slice(head); list = []; head = 0; return old; },
  };
};

// ---------------------------------------------------------------------- lo que comprueba WebIDL

const on = (method, name) => `Failed to execute '${method}' on '${name}': `;
const making = (name) => `Failed to construct '${name}': `;
const need = (args, count, what) => { if (args.length < count) throw new TypeError(`${what}${count} argument${count === 1 ? '' : 's'} required, but only ${args.length} present.`); };
const illegal = (what = '') => { throw new TypeError(`${what}Illegal invocation`); };
const isObject = (v) => (typeof v === 'object' && v !== null) || typeof v === 'function';
const dictionary = (v, name, what) => { if (v === undefined || v === null) return {}; if (!isObject(v)) throw new TypeError(`${what}The provided value is not of type '${name}'.`); return v; };
/** Un entero sin signo de los que no admiten otra cosa (`[EnforceRange]`). */
const count = (v, what) => {
  const n = Number(v);
  if (!Number.isFinite(n) || Math.trunc(n) < 0 || Math.trunc(n) > Number.MAX_SAFE_INTEGER) throw new TypeError(`${what}Value is ${Number.isNaN(n) ? 'not a valid' : 'outside the'} 'unsigned long long' value${Number.isNaN(n) ? '' : ' range'}.`);
  return Math.trunc(n);
};
/** Los miembros de `underlyingSource` y compañía que son funciones, ya atados a su objeto. */
const algorithms = (from, name, keys, what) => {
  const out = {};
  for (const key of keys) {
    const f = from[key];
    if (f === undefined) continue;
    if (typeof f !== 'function') throw new TypeError(`${what}${name}.${key} must be a function or undefined`);
    out[key] = (...args) => call.call(f, from, ...args);
  }
  return out;
};
/** Llama a una función de la página y devuelve siempre una promesa. */
const promised = (f, ...args) => { try { return resolved(f(...args)); } catch (e) { return rejected(e); } };
const underlying = (v, what) => { if (v === null) throw new TypeError(`${what}Cannot convert undefined or null to object`); return v === undefined ? {} : Object(v); };
const highWaterMark = (strategy, other, what) => {
  const own = strategy.highWaterMark;
  if (own === undefined) return other;
  const n = Number(own);
  if (Number.isNaN(n) || n < 0) throw new RangeError(`${what}A queuing strategy's highWaterMark property must be a nonnegative, non-NaN number`);
  return n;
};
const sizer = (strategy, what) => {
  const { size } = strategy;
  if (size === undefined) return () => 1;
  if (typeof size !== 'function') throw new TypeError(`${what}A queuing strategy's size property must be a function`);
  return (chunk) => size(chunk);
};
/** Lo que ha dicho que mide un trozo. */
const checkSize = (n, what) => {
  n = Number(n);
  if (!(n >= 0) || n === Infinity) throw new RangeError(`${what}The return value of a queuing strategy's size function must be a finite, non-NaN, non-negative number`);
  return n;
};
/** Lo de los prototipos se ve al recorrerlos, como en todas las interfaces del navegador. */
const publish = (...classes) => {
  for (const C of classes) {
    // Las que solo se crean aquí dentro no dicen que admiten nada.
    if (C.length === 2) Object.defineProperty(C, 'length', { value: 0, configurable: true });
    for (const key of Object.getOwnPropertyNames(C.prototype)) if (key !== 'constructor') Object.defineProperty(C.prototype, key, { enumerable: true });
  }
  expose(...classes);
};
const made = Symbol('hecho aquí');

// ---------------------------------------------------------------------- el flujo

let streamOf, readerOf, byobOf, controllerOf, wrapStream;
const newStream = () => ({ self: null, state: 'readable', reader: null, error: undefined, isDisturbed: false, controller: null });

class ReadableStream {
  #s = newStream();
  static {
    streamOf = (x) => (isObject(x) && #s in x ? x.#s : null);
    wrapStream = (s) => { const x = new ReadableStream(made); x.#s = s; s.self = x; return x; };
  }
  constructor(source = undefined, strategy = undefined) {
    if (source === made) return;
    const what = making('ReadableStream'), s = this.#s;
    s.self = this;
    const from = underlying(source, what), { type } = from;
    strategy = strategy === undefined || strategy === null ? {} : Object(strategy);
    if (type !== undefined && String(type) !== 'bytes') throw new RangeError(`${what}Invalid type is specified`);
    if (type !== undefined) {
      if (strategy.size !== undefined) throw new RangeError(`${what}Cannot create byte stream with size() defined on the strategy`);
      const most = highWaterMark(strategy, 0, what);
      let each = from.autoAllocateChunkSize;
      if (each !== undefined) { each = count(each, `${what}Failed to read the 'autoAllocateChunkSize' property from 'UnderlyingSource': `); if (each === 0) throw new TypeError(`${what}autoAllocateChunkSize cannot be 0`); }
      setUpBytes(s, algorithms(from, 'underlyingSource', ['cancel', 'pull', 'start'], what), most, each);
    } else {
      const size = sizer(strategy, what), most = highWaterMark(strategy, 1, what);
      setUp(s, algorithms(from, 'underlyingSource', ['cancel', 'pull', 'start'], what), most, size);
    }
  }
  get locked() { return (streamOf(this) ?? illegal()).reader !== null; }
  cancel(reason = undefined) {
    return attempt(() => {
      const what = on('cancel', 'ReadableStream'), s = streamOf(this) ?? illegal(what);
      if (s.reader) throw new TypeError(`${what}Cannot cancel a locked stream`);
      return cancelStream(s, reason);
    });
  }
  getReader(options = undefined) {
    const s = streamOf(this) ?? illegal(), what = on('getReader', 'ReadableStream'), { mode } = dictionary(options, 'ReadableStreamGetReaderOptions', what);
    if (mode === undefined) return newReader(s, what);
    if (String(mode) !== 'byob') throw new TypeError(`${what}Failed to read the 'mode' property from 'ReadableStreamGetReaderOptions': The provided value '${mode}' is not a valid enum value of type ReadableStreamReaderMode.`);
    return newByobReader(s, what);
  }
  pipeThrough(transform, options = undefined) {
    const s = streamOf(this) ?? illegal(), what = on('pipeThrough', 'ReadableStream');
    need(arguments, 1, what);
    const pair = dictionary(transform, 'ReadableWritablePair', what), member = (name, find, C) => {
      const from = `${what}Failed to read the '${name}' property from 'ReadableWritablePair': `, v = pair[name];
      if (v === undefined) throw new TypeError(`${from}Required member is undefined.`);
      if (!find(v)) throw new TypeError(`${from}Failed to convert value to '${C}'.`);
      return v;
    };
    const readable = member('readable', streamOf, 'ReadableStream'), writable = faro.streams.writableOf(member('writable', faro.streams.writableOf, 'WritableStream')), how = faro.streams.pipeOptions(options, what);
    if (s.reader) throw new TypeError(`${what}Cannot pipe a locked stream`);
    if (writable.writer) throw new TypeError(`${what}parameter 1's 'writable' is locked`);
    quiet(faro.streams.pipe(s, writable, how));
    return readable;
  }
  pipeTo(destination, options = undefined) {
    const given = arguments, what = on('pipeTo', 'ReadableStream');
    return attempt(() => {
      const s = streamOf(this) ?? illegal(what);
      need(given, 1, what);
      const to = faro.streams.writableOf(destination);
      if (!to) throw new TypeError(`${what}parameter 1 is not of type 'WritableStream'.`);
      const how = faro.streams.pipeOptions(options, what);
      if (s.reader) throw new TypeError(`${what}Cannot pipe a locked stream`);
      if (to.writer) throw new TypeError(`${what}Cannot pipe to a locked stream`);
      return faro.streams.pipe(s, to, how);
    });
  }
  tee() {
    const s = streamOf(this) ?? illegal();
    return faro.streams.tee(s, on('tee', 'ReadableStream')).map(wrapStream);
  }
  values(options = undefined) {
    const s = streamOf(this) ?? illegal(), what = on('values', 'ReadableStream'), { preventCancel } = dictionary(options, 'ReadableStreamIteratorOptions', what);
    return iterate(readerOf(newReader(s, what)), !!preventCancel);
  }
  static from(source) {
    const what = on('from', 'ReadableStream');
    need(arguments, 1, what);
    return wrapStream(faro.streams.fromIterable(source, what));
  }
}
Object.defineProperty(ReadableStream.prototype, Symbol.asyncIterator, { value: ReadableStream.prototype.values, writable: true, configurable: true });

/** Llama a algo que devuelve una promesa. Lo que falle antes de tenerla también sale por ella. */
const attempt = (f) => { try { return f(); } catch (e) { return rejected(e); } };

/** `ReadableStreamCancel`. */
const cancelStream = (s, reason) => {
  s.isDisturbed = true;
  if (s.state === 'closed') return resolved(undefined);
  if (s.state === 'errored') return rejected(s.error);
  closeStream(s);
  if (s.reader?.intos) for (const into of s.reader.intos.clear()) into.close(undefined);
  return then(s.controller.cancelSteps(reason), noop);
};
/** `ReadableStreamClose`. */
const closeStream = (s) => {
  s.state = 'closed';
  const r = s.reader;
  if (!r) return;
  r.closed.ok(undefined);
  if (r.reads) for (const read of r.reads.clear()) read.close();
};
/** `ReadableStreamError`. */
const errorStream = (s, e) => {
  s.state = 'errored';
  s.error = e;
  const r = s.reader;
  if (!r) return;
  r.closed.no(e);
  quiet(r.closed.promise);
  for (const read of (r.reads ?? r.intos).clear()) read.error(e);
};
/** Entrega un trozo a quien lleva más tiempo esperando. */
const giveChunk = (s, chunk, done) => { const read = s.reader.reads.shift(); if (done) read.close(); else read.chunk(chunk); };
const giveView = (s, view, done) => { const into = s.reader.intos.shift(); if (done) into.close(view); else into.chunk(view); };
const waiting = (s) => s.reader?.reads?.length ?? 0, waitingViews = (s) => s.reader?.intos?.length ?? 0;

// ---------------------------------------------------------------------- lectores

const GONE = 'This readable stream reader has been released and cannot be used to ';
/** `ReadableStreamReaderGenericInitialize`. */
const attach = (r, s) => {
  r.stream = s;
  s.reader = r;
  r.closed = defer();
  if (s.state === 'closed') r.closed.ok(undefined);
  else if (s.state === 'errored') { r.closed.no(s.error); quiet(r.closed.promise); }
};
/** `ReadableStreamReaderGenericRelease`, y lo que hace después cada lector con lo que aún esperaba. */
const release = (r, message) => {
  const s = r.stream;
  if (!s) return;
  const gone = new TypeError(`${GONE}monitor the stream's state`);
  if (s.state !== 'readable') r.closed = defer();
  r.closed.no(gone);
  quiet(r.closed.promise);
  s.controller.releaseSteps();
  s.reader = null;
  r.stream = null;
  const e = new TypeError(message);
  for (const read of (r.reads ?? r.intos).clear()) read.error(e);
};
const readerMembers = (find, name) => ({
  get closed() { const r = find(this); return r ? r.closed.promise : rejected(new TypeError(`Failed to read the 'closed' property from '${name}': Illegal invocation`)); },
  cancel(reason = undefined) {
    return attempt(() => {
      const what = on('cancel', name), r = find(this) ?? illegal(what);
      if (!r.stream) throw new TypeError(`${what}${GONE}cancel its previous owner stream`);
      return cancelStream(r.stream, reason);
    });
  },
});
const answerTo = (d) => ({ chunk: (value) => d.ok({ done: false, value }), close: (value) => d.ok({ done: true, value }), error: d.no });

class ReadableStreamDefaultReader {
  #s = { stream: null, closed: null, reads: newQueue(), intos: null };
  static { readerOf = (x) => (isObject(x) && #s in x ? x.#s : null); }
  constructor(stream, key = undefined) {
    if (key === made) return;
    const what = making('ReadableStreamDefaultReader');
    need(arguments, 1, what);
    lock(this.#s, streamOf(stream), 'ReadableStreamDefaultReader', what);
  }
  read() {
    return attempt(() => {
      const what = on('read', 'ReadableStreamDefaultReader'), r = readerOf(this) ?? illegal(what);
      if (!r.stream) throw new TypeError(`${what}${GONE}read from its previous owner stream`);
      const d = defer();
      readChunk(r, answerTo(d));
      return d.promise;
    });
  }
  releaseLock() { release(readerOf(this) ?? illegal(), 'Releasing Default reader'); }
}
faro.mixin(ReadableStreamDefaultReader.prototype, readerMembers((x) => readerOf(x), 'ReadableStreamDefaultReader'));
/** `ReadableStreamDefaultReaderRead`. */
const readChunk = (r, request) => {
  const s = r.stream;
  s.isDisturbed = true;
  if (s.state === 'closed') request.close(); else if (s.state === 'errored') request.error(s.error); else s.controller.pullSteps(request);
};
/** Se queda con un flujo, si se puede. */
const lock = (r, s, name, what) => {
  if (!s) throw new TypeError(`${what}parameter 1 is not of type 'ReadableStream'.`);
  if (s.reader) throw new TypeError(`${what}${name} constructor can only accept readable streams that are not yet locked to a reader`);
  if (r.intos && !s.controller.isBytes) throw new TypeError(`${what}Cannot use a BYOB reader with a non-byte stream`);
  attach(r, s);
};
const newReader = (s, what) => { const x = new ReadableStreamDefaultReader(null, made); lock(readerOf(x), s, 'ReadableStreamDefaultReader', what); return x; };
const newByobReader = (s, what) => { const x = new ReadableStreamBYOBReader(null, made); lock(byobOf(x), s, 'ReadableStreamBYOBReader', what); return x; };

class ReadableStreamBYOBReader {
  #s = { stream: null, closed: null, reads: null, intos: newQueue() };
  static { byobOf = (x) => (isObject(x) && #s in x ? x.#s : null); }
  constructor(stream, key = undefined) {
    if (key === made) return;
    const what = making('ReadableStreamBYOBReader');
    need(arguments, 1, what);
    lock(this.#s, streamOf(stream), 'ReadableStreamBYOBReader', what);
  }
  read(view, options = undefined) {
    const given = arguments;
    return attempt(() => {
      const what = on('read', 'ReadableStreamBYOBReader'), fail = (text, C = TypeError) => { throw new C(what + text); }, r = byobOf(this) ?? illegal(what);
      need(given, 1, what);
      if (!ArrayBuffer.isView(view)) fail("parameter 1 is not of type 'ArrayBufferView'.");
      const { min = 1 } = dictionary(options, 'ReadableStreamBYOBReaderReadOptions', what), least = count(min, `${what}Failed to read the 'min' property from 'ReadableStreamBYOBReaderReadOptions': `), v = readView(view);
      if (v.size === 0 || sizeOf(v.buffer) === 0) fail('This readable stream reader cannot be used to read as the view has byte length equal to 0');
      if (least === 0) fail('min cannot be 0');
      if (least > v.size / v.each) fail(`min cannot be larger than view's ${v.C === DataView ? 'byteLength' : 'length'}`, RangeError);
      if (!r.stream) fail(`${GONE}read from its previous owner stream`);
      const d = defer();
      readInto(r, v, least, answerTo(d));
      return d.promise;
    });
  }
  releaseLock() { release(byobOf(this) ?? illegal(), 'Releasing BYOB reader'); }
}
faro.mixin(ReadableStreamBYOBReader.prototype, readerMembers((x) => byobOf(x), 'ReadableStreamBYOBReader'));
/** `ReadableStreamBYOBReaderRead`. */
const readInto = (r, v, least, request) => {
  const s = r.stream;
  s.isDisturbed = true;
  if (s.state === 'errored') request.error(s.error); else pullInto(s.controller, v, least, request);
};

// ---------------------------------------------------------------------- lo que se recorre con `for await`

const AsyncIteratorPrototype = Object.getPrototypeOf(Object.getPrototypeOf(async function* () {}.prototype)), iterators = new WeakMap();
const iterate = (r, keeps) => { const it = Object.create(iteratorPrototype); iterators.set(it, { r, keeps, isDone: false, ongoing: null }); return it; };
/** Cada petición espera a la anterior. Cuántas microtareas tarda cada cosa es lo que manda Web IDL. */
const inTurn = (it, step) => {
  const o = iterators.get(it);
  if (!o) return rejected(new TypeError('Illegal invocation'));
  o.ongoing = o.ongoing ? then(o.ongoing, () => step(o), () => step(o)) : step(o);
  return o.ongoing;
};
const iteratorPrototype = Object.create(AsyncIteratorPrototype, { [Symbol.toStringTag]: { value: 'ReadableStream AsyncIterator', configurable: true } });
faro.mixin(iteratorPrototype, {
  next() {
    return inTurn(this, (o) => {
      if (o.isDone) return resolved({ done: true, value: undefined });
      const d = defer();
      readChunk(o.r, {
        chunk: (value) => d.ok({ done: false, value }),
        close: () => { release(o.r, ''); d.ok({ done: true, value: undefined }); },
        error: (e) => { release(o.r, ''); d.no(e); },
      });
      return then(d.promise, (x) => { o.ongoing = null; if (x.done) o.isDone = true; return x; }, (e) => { o.ongoing = null; o.isDone = true; throw e; });
    });
  },
  return(value = undefined) {
    const p = inTurn(this, (o) => {
      if (o.isDone) return resolved(value);
      o.isDone = true;
      const end = o.keeps ? resolved(undefined) : cancelStream(o.r.stream, value);
      release(o.r, '');
      return then(end, () => value);
    });
    return then(p, () => ({ done: true, value }));
  },
});
Object.defineProperty(iteratorPrototype.return, 'length', { value: 0, configurable: true });

// ---------------------------------------------------------------------- el controlador corriente

class ReadableStreamDefaultController {
  #s;
  static { controllerOf = (x) => (isObject(x) && #s in x ? x.#s : null); }
  constructor(key, c) { if (key !== made) throw new TypeError(`${making('ReadableStreamDefaultController')}Illegal constructor`); this.#s = c; }
  get desiredSize() { return room(controllerOf(this) ?? illegal()); }
  close() {
    const c = controllerOf(this) ?? illegal(), what = on('close', 'ReadableStreamDefaultController');
    if (!canEnqueue(c)) throw new TypeError(what + (c.stream.state === 'errored' ? 'Cannot close an errored readable stream' : 'Cannot close a readable stream that has already been requested to be closed'));
    closeDefault(c);
  }
  enqueue(chunk = undefined) { enqueue(controllerOf(this) ?? illegal(), chunk, on('enqueue', 'ReadableStreamDefaultController')); }
  error(e = undefined) { errorDefault(controllerOf(this) ?? illegal(), e); }
}
/** `ReadableStreamDefaultControllerGetDesiredSize`. */
const room = (c) => (c.stream.state === 'errored' ? null : c.stream.state === 'closed' ? 0 : c.most - c.size);
/** `ReadableStreamDefaultControllerCanCloseOrEnqueue`. */
const canEnqueue = (c) => !c.isClosing && c.stream.state === 'readable';
const enqueue = (c, chunk, what) => {
  if (!canEnqueue(c)) throw new TypeError(what + (c.stream.state === 'errored' ? 'Cannot enqueue a chunk into an errored readable stream' : 'Cannot enqueue a chunk into a readable stream that is closed or has been requested to be closed'));
  if (waiting(c.stream)) giveChunk(c.stream, chunk, false);
  else {
    let size;
    try { size = checkSize(c.measure(chunk), what); } catch (e) { errorDefault(c, e); throw e; }
    c.queue.push([chunk, size]);
    c.size += size;
  }
  pull(c);
};
const closeDefault = (c) => { c.isClosing = true; if (!c.queue.length) { forget(c); closeStream(c.stream); } };
const errorDefault = (c, e) => { if (c.stream.state !== 'readable') return; c.queue.clear(); c.size = 0; forget(c); errorStream(c.stream, e); };
/** Ya no se va a llamar a nada de la página: que pueda irse. */
const forget = (c) => { c.pull = c.cancel = () => resolved(undefined); c.measure = () => 1; };
/** `ReadableStreamDefaultControllerCallPullIfNeeded`, que sirve también para el de octetos. */
const pull = (c) => {
  if (!c.wantsMore()) return;
  if (c.isPulling) { c.pullsAgain = true; return; }
  c.isPulling = true;
  then(c.pull(), () => { c.isPulling = false; if (c.pullsAgain) { c.pullsAgain = false; pull(c); } }, (e) => c.fail(e));
};
const begin = (c, start) => {
  c.stream.controller = c;
  // Si falla aquí mismo, no llega a haber flujo.
  then(resolved(start?.(c.self)), () => { c.isStarted = true; pull(c); }, (e) => c.fail(e));
};
/** `SetUpReadableStreamDefaultController`. Las funciones ya saben cuál es su objeto. */
const setUp = (s, source, most, measure) => {
  const c = {
    self: null, isBytes: false, stream: s, queue: newQueue(), size: 0, most, measure, isStarted: false, isClosing: false, isPulling: false, pullsAgain: false,
    pull: () => (source.pull ? promised(source.pull, c.self) : resolved(undefined)), cancel: (reason) => (source.cancel ? promised(source.cancel, reason, c.self) : resolved(undefined)),
    wantsMore: () => canEnqueue(c) && c.isStarted && (waiting(s) > 0 || room(c) > 0), fail: (e) => errorDefault(c, e),
    cancelSteps(reason) { c.queue.clear(); c.size = 0; const out = c.cancel(reason); forget(c); return out; },
    pullSteps(request) {
      if (!c.queue.length) { s.reader.reads.push(request); pull(c); return; }
      const [chunk, size] = c.queue.shift();
      c.size = c.queue.length ? Math.max(c.size - size, 0) : 0;
      if (c.isClosing && !c.queue.length) { forget(c); closeStream(s); } else pull(c);
      request.chunk(chunk);
    },
    releaseSteps: noop,
  };
  c.self = new ReadableStreamDefaultController(made, c);
  begin(c, source.start);
  return c;
};

// ---------------------------------------------------------------------- lo que usan las demás partes

faro.streams = {
  then, noop, defer, resolved, rejected, quiet, newQueue, on, making, need, illegal, isObject, dictionary, count, algorithms, promised, underlying, highWaterMark, sizer, checkSize, publish, attempt, made, readableStream: ReadableStream,
  bytesAt, moveBuffer, sliceBuffer, isDetached, sizeOf, readView, setBytes, streamOf, readerOf, byobOf, wrapStream, newStream, cancelStream, closeStream, errorStream, giveChunk, giveView, waiting, waitingViews, release, readChunk, readInto,
  newReader: (s, what) => readerOf(newReader(s, what)), newByobReader: (s, what) => byobOf(newByobReader(s, what)), setUp, begin, pull, forget, room, canEnqueue, enqueue, closeDefault, errorDefault,
};
const setUpBytes = (...args) => faro.streams.setUpBytes(...args), pullInto = (...args) => faro.streams.pullInto(...args);
publish(ReadableStream, ReadableStreamDefaultReader, ReadableStreamBYOBReader, ReadableStreamDefaultController);
