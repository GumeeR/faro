// El controlador de los flujos de octetos (`type: 'bytes'`), que puede escribir directamente en lo que le da quien lee.
const { then, noop, defer, resolved, on, making, need, illegal, isObject, count, promised, publish, made, readView, moveBuffer, sliceBuffer, isDetached, sizeOf, setBytes, bytesAt } = faro.streams;
const { closeStream, errorStream, giveChunk, giveView, waiting, waitingViews, begin, pull, forget, newQueue } = faro.streams, S = faro.streams;

let controllerOf, requestOf;
class ReadableByteStreamController {
  #s;
  static { controllerOf = (x) => (isObject(x) && #s in x ? x.#s : null); }
  constructor(key, c) { if (key !== made) throw new TypeError(`${making('ReadableByteStreamController')}Illegal constructor`); this.#s = c; }
  get byobRequest() { return currentRequest(controllerOf(this) ?? illegal()); }
  get desiredSize() { const c = controllerOf(this) ?? illegal(), { state } = c.stream; return state === 'errored' ? null : state === 'closed' ? 0 : c.most - c.size; }
  close() {
    const c = controllerOf(this) ?? illegal(), what = on('close', 'ReadableByteStreamController');
    if (c.isClosing) throw new TypeError(`${what}Cannot close a readable stream that has already been requested to be closed`);
    if (c.stream.state !== 'readable') throw new TypeError(`${what}Cannot close a readable stream that is not readable`);
    close(c, what);
  }
  enqueue(chunk) {
    const c = controllerOf(this) ?? illegal(), what = on('enqueue', 'ReadableByteStreamController');
    need(arguments, 1, what);
    if (!ArrayBuffer.isView(chunk)) throw new TypeError(`${what}parameter 1 is not of type 'ArrayBufferView'.`);
    const v = readView(chunk);
    if (v.size === 0 || sizeOf(v.buffer) === 0) throw new TypeError(`${what}chunk is empty`);
    if (c.isClosing) throw new TypeError(`${what}close requested already`);
    if (c.stream.state !== 'readable') throw new TypeError(`${what}stream is not readable`);
    enqueue(c, v, what);
  }
  error(e = undefined) { fail(controllerOf(this) ?? illegal(), e); }
}
class ReadableStreamBYOBRequest {
  #s;
  static { requestOf = (x) => (isObject(x) && #s in x ? x.#s : null); }
  constructor(key, q) { if (key !== made) throw new TypeError(`${making('ReadableStreamBYOBRequest')}Illegal constructor`); this.#s = q; }
  get view() { return (requestOf(this) ?? illegal()).view; }
  respond(written) {
    const q = requestOf(this) ?? illegal(), what = on('respond', 'ReadableStreamBYOBRequest');
    need(arguments, 1, what);
    written = count(written, what);
    if (!q.controller) throw new TypeError(`${what}Cannot respond to an invalidated ReadableStreamBYOBRequest`);
    if (isDetached(readView(q.view).buffer)) throw new TypeError(`${what}ArrayBufferView is detached`);
    respond(q.controller, written, what);
  }
  respondWithNewView(view) {
    const q = requestOf(this) ?? illegal(), what = on('respondWithNewView', 'ReadableStreamBYOBRequest');
    need(arguments, 1, what);
    if (!ArrayBuffer.isView(view)) throw new TypeError(`${what}parameter 1 is not of type 'ArrayBufferView'.`);
    if (!q.controller) throw new TypeError(`${what}Cannot respond to an invalidated ReadableStreamBYOBRequest`);
    const v = readView(view);
    if (isDetached(v.buffer)) throw new TypeError(`${what}ViewedArrayBuffer is detached`);
    respondWithView(q.controller, v, what);
  }
}

// Cada entrada de `c.intos` es un «pull-into descriptor»: un sitio que hay que llenar, el que da quien lee o uno reservado aquí. Lleva
// `{ buffer, whole, offset, size, filled, least, each, C, kind }`, donde `whole` es lo que mide el búfer y `kind`, de quién es: 'byob', 'auto' o 'none'.

/** Lo que se está llenando, como lo ve quien llena. */
const currentRequest = (c) => {
  if (!c.request && c.intos.length) {
    const into = c.intos.first;
    c.request = new ReadableStreamBYOBRequest(made, { controller: c, view: bytesAt(into.buffer, into.offset + into.filled, into.size - into.filled) });
  }
  return c.request;
};
const dropRequest = (c) => { if (!c.request) return; const q = requestOf(c.request); q.controller = null; q.view = null; c.request = null; };
const isOver = (c) => c.isClosing || c.stream.state !== 'readable';
const canPull = (c) => !isOver(c) && c.isStarted && (waiting(c.stream) > 0 || waitingViews(c.stream) > 0 || c.most - c.size > 0);
const clear = (c) => { c.queue.clear(); c.size = 0; };
const fail = (c, e) => { if (c.stream.state !== 'readable') return; dropRequest(c); c.intos.clear(); clear(c); forget(c); errorStream(c.stream, e); };
/** `ReadableByteStreamControllerClose`. */
const close = (c, what) => {
  if (isOver(c)) return;
  if (c.size > 0) { c.isClosing = true; return; }
  if (c.intos.length && c.intos.first.filled % c.intos.first.each) {
    const e = new TypeError(`${what}Cannot close while responding`);
    fail(c, e);
    throw e;
  }
  forget(c);
  closeStream(c.stream);
};
const put = (c, buffer, offset, size) => { c.queue.push({ buffer, offset, size }); c.size += size; };
/** Guarda una copia de un trozo. */
const putCopy = (c, buffer, offset, size) => {
  let copy;
  try { copy = sliceBuffer(buffer, offset, offset + size); } catch (e) { fail(c, e); throw e; }
  put(c, copy, 0, size);
};
/** Lo que se había reservado aquí para alguien que ya no está pasa a la cola. */
const putDetached = (c, into) => { if (into.filled > 0) putCopy(c, into.buffer, into.offset, into.filled); c.intos.shift(); };
/** `ReadableByteStreamControllerEnqueue`. */
const enqueue = (c, v, what) => {
  const s = c.stream;
  if (isOver(c)) return;
  if (isDetached(v.buffer)) throw new TypeError(`${what}chunk is detached`);
  const buffer = moveBuffer(v.buffer);
  if (c.intos.length) {
    const into = c.intos.first;
    if (isDetached(into.buffer)) throw new TypeError(`${what}first pending read-into's buffer is detached`);
    dropRequest(c);
    into.buffer = moveBuffer(into.buffer);
    if (into.kind === 'none') putDetached(c, into);
  }
  if (s.reader?.reads) {
    // Primero, quien ya esperaba, con lo que hubiera en la cola.
    while (waiting(s) && c.size > 0) fillRequest(c, s.reader.reads.shift());
    if (!waiting(s)) put(c, buffer, v.offset, v.size);
    else { if (c.intos.length) c.intos.shift(); giveChunk(s, bytesAt(buffer, v.offset, v.size), false); }
  } else if (s.reader?.intos) {
    put(c, buffer, v.offset, v.size);
    for (const into of serve(c)) commit(s, into);
  } else put(c, buffer, v.offset, v.size);
  pull(c);
};
/** Lo primero de la cola, a quien pide un trozo cualquiera. */
const fillRequest = (c, request) => {
  const { buffer, offset, size } = c.queue.shift();
  c.size -= size;
  drained(c);
  request.chunk(bytesAt(buffer, offset, size));
};
const drained = (c) => { if (c.size === 0 && c.isClosing) { forget(c); closeStream(c.stream); } else pull(c); };
/** Pasa de la cola a un sitio lo que quepa. Verdadero si con eso ya se puede entregar. */
const fillFromQueue = (c, into) => {
  const most = Math.min(c.size, into.size - into.filled), end = into.filled + most, isReady = end >= into.least;
  let left = isReady ? end - (end % into.each) - into.filled : most;
  while (left > 0) {
    const head = c.queue.first, some = Math.min(left, head.size);
    setBytes(new Uint8Array(into.buffer, into.offset + into.filled, some), bytesAt(head.buffer, head.offset, some));
    if (head.size === some) c.queue.shift(); else { head.offset += some; head.size -= some; }
    c.size -= some;
    left -= some;
    into.filled += some;
  }
  return isReady;
};
/** Llena con la cola los sitios que esperan, y devuelve los que ya están. */
const serve = (c) => { const out = []; while (c.intos.length && c.size > 0 && fillFromQueue(c, c.intos.first)) out.push(c.intos.shift()); return out; };
/** `ReadableByteStreamControllerCommitPullIntoDescriptor`. */
const commit = (s, into) => { const isDone = s.state === 'closed', view = convert(into); if (into.kind === 'auto') giveChunk(s, view, isDone); else giveView(s, view, isDone); };
const convert = (into) => new into.C(moveBuffer(into.buffer), into.offset, into.filled / into.each);

/** `ReadableByteStreamControllerPullInto`. */
S.pullInto = (c, v, least, request) => {
  const s = c.stream;
  let buffer;
  try { buffer = moveBuffer(v.buffer); } catch (e) { request.error(e); return; }
  const into = { buffer, whole: sizeOf(buffer), offset: v.offset, size: v.size, filled: 0, least: least * v.each, each: v.each, C: v.C, kind: 'byob' };
  if (c.intos.length) { c.intos.push(into); s.reader.intos.push(request); return; }
  if (s.state === 'closed') { request.close(new v.C(into.buffer, into.offset, 0)); return; }
  if (c.size > 0) {
    if (fillFromQueue(c, into)) { const view = convert(into); drained(c); request.chunk(view); return; }
    if (c.isClosing) { const e = new TypeError('Insufficient bytes to fill elements in the given buffer'); fail(c, e); request.error(e); return; }
  }
  c.intos.push(into);
  s.reader.intos.push(request);
  pull(c);
};
const respond = (c, written, what) => {
  const into = c.intos.first, isClosed = c.stream.state === 'closed';
  if (isClosed) { if (written !== 0) throw new TypeError(`${what}bytes written is not 0`); }
  else {
    if (written === 0) throw new TypeError(`${what}bytes written is 0`);
    if (into.filled + written > into.size) throw new RangeError(`${what}available read buffer is too small for specified number of bytes`);
  }
  into.buffer = moveBuffer(into.buffer);
  finish(c, written);
};
const respondWithView = (c, v, what) => {
  const into = c.intos.first, bad = (text) => { throw new RangeError(what + text); };
  if (c.stream.state === 'closed') { if (v.size !== 0) throw new TypeError(`${what}view's byte length is not 0`); }
  else if (v.size === 0) throw new TypeError(`${what}view's byte length is 0`);
  if (into.offset + into.filled !== v.offset) bad("supplied view's byte offset doesn't match the expected value");
  if (into.whole !== sizeOf(v.buffer)) bad('buffer byte lengths are not equal');
  if (into.filled + v.size > into.size) bad('supplied view is too large for the read buffer');
  into.buffer = moveBuffer(v.buffer);
  finish(c, v.size);
};
/** `ReadableByteStreamControllerRespondInternal`. */
const finish = (c, written) => {
  const s = c.stream, into = c.intos.first;
  dropRequest(c);
  if (s.state === 'closed') {
    if (into.kind === 'none') c.intos.shift();
    if (s.reader?.intos) { const all = []; while (all.length < waitingViews(s)) all.push(c.intos.shift()); for (const one of all) commit(s, one); }
  } else {
    into.filled += written;
    if (into.kind === 'none') { putDetached(c, into); for (const one of serve(c)) commit(s, one); }
    else if (into.filled >= into.least) {
      c.intos.shift();
      // Lo que no llega a un elemento entero vuelve a la cola.
      const rest = into.filled % into.each;
      if (rest > 0) { const end = into.offset + into.filled; putCopy(c, into.buffer, end - rest, rest); }
      into.filled -= rest;
      const ready = serve(c);
      commit(s, into);
      for (const one of ready) commit(s, one);
    }
  }
  pull(c);
};

/** `SetUpReadableByteStreamController`. */
S.setUpBytes = (s, source, most, each) => {
  const c = {
    self: null, isBytes: true, stream: s, queue: newQueue(), size: 0, most, intos: newQueue(), request: null, isStarted: false, isClosing: false, isPulling: false, pullsAgain: false,
    pull: () => (source.pull ? promised(source.pull, c.self) : resolved(undefined)), cancel: (reason) => (source.cancel ? promised(source.cancel, reason, c.self) : resolved(undefined)),
    wantsMore: () => canPull(c), fail: (e) => fail(c, e),
    cancelSteps(reason) { dropRequest(c); c.intos.clear(); clear(c); const out = c.cancel(reason); forget(c); return out; },
    pullSteps(request) {
      if (c.size > 0) { fillRequest(c, request); return; }
      if (each !== undefined) {
        let buffer;
        try { buffer = new ArrayBuffer(each); } catch (e) { request.error(e); return; }
        c.intos.push({ buffer, whole: each, offset: 0, size: each, filled: 0, least: 1, each: 1, C: Uint8Array, kind: 'auto' });
      }
      s.reader.reads.push(request);
      pull(c);
    },
    // Lo que se estuviera llenando ya no es para nadie, pero quien lo llena puede no haber terminado.
    releaseSteps() { if (!c.intos.length) return; const into = c.intos.first; into.kind = 'none'; c.intos.clear(); c.intos.push(into); },
  };
  c.self = new ReadableByteStreamController(made, c);
  begin(c, source.start);
  return c;
};
S.closeBytes = (c) => { if (!isOver(c)) close(c, ''); };
S.enqueueBytes = (c, v) => enqueue(c, v, '');
S.failBytes = fail;
/** Contesta a la petición que haya con los octetos de una vista que hay que guardar como propia. */
S.respondWithView = (c, v) => respondWithView(c, v, '');
S.respond = (c, written) => respond(c, written, '');
S.currentRequest = currentRequest;
publish(ReadableByteStreamController, ReadableStreamBYOBRequest);
