// Flujos en los que se escribe: `WritableStream`, su escritor y su controlador.
const { then, noop, defer, resolved, rejected, quiet, on, making, need, illegal, isObject, algorithms, promised, underlying, highWaterMark, sizer, checkSize, publish, attempt, made, newQueue } = faro.streams, S = faro.streams, { AbortController } = globalThis;

let writableOf, writerOf, controllerOf, wrap;
const newStream = () => ({ self: null, state: 'writable', error: undefined, writer: null, controller: null, writes: newQueue(), writing: null, closing: null, isClosingNow: false, aborting: null, isFull: false });
class WritableStream {
  #s = newStream();
  static {
    writableOf = (x) => (isObject(x) && #s in x ? x.#s : null);
    wrap = (s) => { const x = new WritableStream(made); x.#s = s; s.self = x; return x; };
  }
  constructor(sink = undefined, strategy = undefined) {
    if (sink === made) return;
    const what = making('WritableStream'), s = this.#s, from = underlying(sink, what);
    s.self = this;
    if (from.type !== undefined) throw new RangeError(`${what}Invalid type is specified`);
    strategy = strategy === undefined || strategy === null ? {} : Object(strategy);
    const size = sizer(strategy, what), most = highWaterMark(strategy, 1, what);
    setUp(s, algorithms(from, 'underlyingSink', ['abort', 'close', 'start', 'write'], what), most, size);
  }
  get locked() { return (writableOf(this) ?? illegal()).writer !== null; }
  abort(reason = undefined) {
    return attempt(() => {
      const what = on('abort', 'WritableStream'), s = writableOf(this) ?? illegal(what);
      if (s.writer) throw new TypeError(`${what}Cannot abort a locked stream`);
      return abort(s, reason);
    });
  }
  close() {
    return attempt(() => {
      const what = on('close', 'WritableStream'), s = writableOf(this) ?? illegal(what);
      if (s.writer) throw new TypeError(`${what}Cannot close a locked stream`);
      if (isClosing(s)) throw new TypeError(`${what}Cannot close a closed or closing stream`);
      return close(s);
    });
  }
  getWriter() { const x = new WritableStreamDefaultWriter(null, made); lock(writerOf(x), writableOf(this) ?? illegal(), on('getWriter', 'WritableStream')); return x; }
}
const isClosing = (s) => s.closing !== null;
/** `WritableStreamAbort`. */
const abort = (s, reason) => {
  if (s.state === 'closed' || s.state === 'errored') return resolved(undefined);
  s.controller.stop(reason);
  if (s.state === 'closed' || s.state === 'errored') return resolved(undefined);
  if (s.aborting) return s.aborting.promise;
  const wasErroring = s.state === 'erroring', d = defer();
  Object.assign(d, { reason: wasErroring ? undefined : reason, wasErroring });
  s.aborting = d;
  if (!wasErroring) startErroring(s, reason);
  return d.promise;
};
/** `WritableStreamClose`. */
const close = (s) => {
  if (s.state === 'closed' || s.state === 'errored') return rejected(new TypeError(`Cannot close a ${s.state.toUpperCase()} writable stream`));
  s.closing = defer();
  if (s.writer && s.isFull && s.state === 'writable') s.writer.ready.ok(undefined);
  const c = s.controller;
  c.queue.push([made, 0]);
  advance(c);
  return s.closing.promise;
};
const deal = (s, e) => { if (s.state === 'writable') startErroring(s, e); else finishErroring(s); };
const startErroring = (s, e) => {
  s.state = 'erroring';
  s.error = e;
  if (s.writer) failReady(s.writer, e);
  if (!isBusy(s) && s.controller.isStarted) finishErroring(s);
};
const isBusy = (s) => s.writing !== null || s.isClosingNow;
const finishErroring = (s) => {
  s.state = 'errored';
  s.controller.queue.clear();
  s.controller.size = 0;
  for (const write of s.writes.clear()) write.no(s.error);
  const d = s.aborting;
  if (!d) { failClosed(s); return; }
  s.aborting = null;
  if (d.wasErroring) { d.no(s.error); failClosed(s); return; }
  then(s.controller.abortSteps(d.reason), () => { d.ok(undefined); failClosed(s); }, (e) => { d.no(e); failClosed(s); });
};
const failClosed = (s) => {
  if (s.closing) { s.closing.no(s.error); s.closing = null; }
  if (s.writer) { s.writer.closed.no(s.error); quiet(s.writer.closed.promise); }
};
const failReady = (w, e) => { if (!w.ready.isPending) w.ready = defer(); w.ready.no(e); quiet(w.ready.promise); };
const setFull = (s, isFull) => {
  if (s.writer && isFull !== s.isFull) { if (isFull) s.writer.ready = defer(); else s.writer.ready.ok(undefined); }
  s.isFull = isFull;
};

// ---------------------------------------------------------------------- escritor

const GONE = 'This writable stream writer has been released and cannot be ';
class WritableStreamDefaultWriter {
  #s = { stream: null, closed: null, ready: null };
  static { writerOf = (x) => (isObject(x) && #s in x ? x.#s : null); }
  constructor(stream, key = undefined) {
    if (key === made) return;
    const what = making('WritableStreamDefaultWriter');
    need(arguments, 1, what);
    lock(this.#s, writableOf(stream), what);
  }
  get closed() { const w = writerOf(this); return w ? w.closed.promise : rejected(new TypeError("Failed to read the 'closed' property from 'WritableStreamDefaultWriter': Illegal invocation")); }
  get desiredSize() {
    const w = writerOf(this) ?? illegal();
    if (!w.stream) throw new TypeError(`Failed to read the 'desiredSize' property from 'WritableStreamDefaultWriter': ${GONE}used to get the desiredSize`);
    return room(w.stream);
  }
  get ready() { const w = writerOf(this); return w ? w.ready.promise : rejected(new TypeError("Failed to read the 'ready' property from 'WritableStreamDefaultWriter': Illegal invocation")); }
  abort(reason = undefined) { return attempt(() => abort(owned(this, 'abort', 'aborted').stream, reason)); }
  close() {
    return attempt(() => {
      const { stream } = owned(this, 'close', 'closed');
      if (isClosing(stream)) throw new TypeError(`${on('close', 'WritableStreamDefaultWriter')}Cannot close a closed or closing stream`);
      return close(stream);
    });
  }
  releaseLock() { const w = writerOf(this) ?? illegal(); if (w.stream) release(w); }
  write(chunk = undefined) { return attempt(() => write(owned(this, 'write', 'written to'), chunk)); }
}
const owned = (x, name, verb) => {
  const what = on(name, 'WritableStreamDefaultWriter'), w = writerOf(x) ?? illegal(what);
  if (!w.stream) throw new TypeError(what + GONE + verb);
  return w;
};
/** `SetUpWritableStreamDefaultWriter`. */
const lock = (w, s, what) => {
  if (!s) throw new TypeError(`${what}parameter 1 is not of type 'WritableStream'.`);
  if (s.writer) throw new TypeError(`${what}Cannot create writer when WritableStream is locked`);
  w.stream = s;
  s.writer = w;
  w.closed = defer();
  w.ready = defer();
  if (s.state === 'writable') { if (isClosing(s) || !s.isFull) w.ready.ok(undefined); }
  else if (s.state === 'closed') { w.ready.ok(undefined); w.closed.ok(undefined); }
  else { failReady(w, s.error); if (s.state === 'errored') { w.closed.no(s.error); quiet(w.closed.promise); } }
};
const room = (s) => (s.state === 'errored' || s.state === 'erroring' ? null : s.state === 'closed' ? 0 : s.controller.most - s.controller.size);
/** `WritableStreamDefaultWriterRelease`. */
const release = (w) => {
  const e = new TypeError(`${GONE}used to monitor the stream's state`);
  failReady(w, e);
  if (!w.closed.isPending) w.closed = defer();
  w.closed.no(e);
  quiet(w.closed.promise);
  w.stream.writer = null;
  w.stream = null;
};
/** `WritableStreamDefaultWriterWrite`. */
const write = (w, chunk) => {
  const s = w.stream, c = s.controller, size = c.sizeFor(chunk);
  if (s !== w.stream) return rejected(new TypeError(`${on('write', 'WritableStreamDefaultWriter')}${GONE}written to`));
  if (s.state === 'errored') return rejected(s.error);
  if (isClosing(s)) return rejected(new TypeError('Cannot write to a closing writable stream'));
  if (s.state === 'closed') return rejected(new TypeError('Cannot write to a CLOSED writable stream'));
  if (s.state === 'erroring') return rejected(s.error);
  const d = defer();
  s.writes.push(d);
  c.queue.push([chunk, size]);
  c.size += size;
  if (!isClosing(s) && s.state === 'writable') setFull(s, isFull(c));
  advance(c);
  return d.promise;
};

// ---------------------------------------------------------------------- controlador

class WritableStreamDefaultController {
  #s;
  static { controllerOf = (x) => (isObject(x) && #s in x ? x.#s : null); }
  constructor(key, c) { if (key !== made) throw new TypeError(`${making('WritableStreamDefaultController')}Illegal constructor`); this.#s = c; }
  get signal() { return (controllerOf(this) ?? illegal()).signal; }
  error(e = undefined) { const c = controllerOf(this) ?? illegal(); if (c.stream.state === 'writable') fail(c, e); }
}
const isFull = (c) => c.most - c.size <= 0;
const fail = (c, e) => { forget(c); startErroring(c.stream, e); };
const forget = (c) => { c.write = c.close = c.abort = () => resolved(undefined); c.measure = () => 1; };
/** `WritableStreamDefaultControllerAdvanceQueueIfNeeded`. */
const advance = (c) => {
  const s = c.stream;
  if (!c.isStarted || s.writing) return;
  if (s.state === 'erroring') { finishErroring(s); return; }
  if (!c.queue.length) return;
  const [chunk, size] = c.queue.first;
  if (chunk === made) {
    s.isClosingNow = true;
    c.queue.shift();
    const end = c.close();
    forget(c);
    then(end, () => {
      s.isClosingNow = false;
      s.closing.ok(undefined);
      s.closing = null;
      if (s.state === 'erroring') { s.error = undefined; if (s.aborting) { s.aborting.ok(undefined); s.aborting = null; } }
      s.state = 'closed';
      s.writer?.closed.ok(undefined);
    }, (e) => {
      s.isClosingNow = false;
      s.closing.no(e);
      s.closing = null;
      if (s.aborting) { s.aborting.no(e); s.aborting = null; }
      deal(s, e);
    });
    return;
  }
  s.writing = s.writes.shift();
  then(c.write(chunk), () => {
    s.writing.ok(undefined);
    s.writing = null;
    c.queue.shift();
    c.size = c.queue.length ? Math.max(c.size - size, 0) : 0;
    if (!isClosing(s) && s.state === 'writable') setFull(s, isFull(c));
    advance(c);
  }, (e) => {
    if (s.state === 'writable') forget(c);
    s.writing.no(e);
    s.writing = null;
    deal(s, e);
  });
};
/** `SetUpWritableStreamDefaultController`. */
const setUp = (s, sink, most, measure) => {
  // Casi nadie mira la señal: se hace cuando la piden.
  let own = null;
  const c = {
    self: null, stream: s, queue: newQueue(), size: 0, most, measure, isStarted: false,
    get signal() { return (own ??= new AbortController()).signal; }, stop(reason) { (own ??= new AbortController()).abort(reason); },
    write: (chunk) => (sink.write ? promised(sink.write, chunk, c.self) : resolved(undefined)), close: () => (sink.close ? promised(sink.close) : resolved(undefined)), abort: (reason) => (sink.abort ? promised(sink.abort, reason) : resolved(undefined)),
    abortSteps(reason) { const out = c.abort(reason); forget(c); return out; },
    sizeFor(chunk) { try { return checkSize(c.measure(chunk), on('write', 'WritableStreamDefaultWriter')); } catch (e) { if (s.state === 'writable') fail(c, e); return 1; } },
  };
  s.controller = c;
  c.self = new WritableStreamDefaultController(made, c);
  setFull(s, isFull(c));
  then(resolved(sink.start?.(c.self)), () => { c.isStarted = true; advance(c); }, (e) => { c.isStarted = true; deal(s, e); });
  return c;
};

Object.assign(S, {
  writableOf, wrapWritable: wrap, newWritable: newStream, setUpWritable: setUp, abortWritable: abort, closeWritable: close, isClosing, writeTo: write, releaseWriter: release, startErroring, roomIn: room,
  newWriter: (s) => { const x = new WritableStreamDefaultWriter(null, made); lock(writerOf(x), s, ''); return writerOf(x); },
  failWritable: (s, e) => { if (s.state === 'writable') fail(s.controller, e); },
});
publish(WritableStream, WritableStreamDefaultWriter, WritableStreamDefaultController);
