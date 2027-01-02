// Lo que une unos flujos con otros: `pipeTo`, `tee`, `ReadableStream.from`, `TransformStream` y las estrategias de cola.
const { then, noop, defer, resolved, rejected, quiet, on, making, need, illegal, isObject, dictionary, algorithms, promised, underlying, highWaterMark, sizer, publish, made } = faro.streams;
const { bytesAt, moveBuffer, sliceBuffer, readView, newStream, wrapStream, cancelStream, release, readChunk, readInto, newReader, newByobReader, setUp, setUpBytes, pull, enqueue, closeDefault, errorDefault, canEnqueue, waitingViews } = faro.streams;
const S = faro.streams, G = globalThis;

/** `StreamPipeOptions`. */
S.pipeOptions = (options, what) => {
  const o = dictionary(options, 'StreamPipeOptions', what), preventAbort = !!o.preventAbort, preventCancel = !!o.preventCancel, preventClose = !!o.preventClose, { signal } = o;
  if (signal !== undefined && !faro.signalOf(signal)) throw new TypeError(`${what}Failed to read the 'signal' property from 'StreamPipeOptions': Failed to convert value to 'AbortSignal'.`);
  return { preventAbort, preventCancel, preventClose, signal };
};

/** `ReadableStreamPipeTo`. */
S.pipe = (source, to, { preventAbort, preventCancel, preventClose, signal }) => {
  const r = newReader(source, ''), w = S.newWriter(to), done = defer();
  let isEnding = false, isStarting = true, last = null, isWriting = false, isHeld = false, whenWritten = null, stopHearing = noop;
  source.isDisturbed = true;
  const finish = (isError, e) => { S.releaseWriter(w); release(r, ''); stopHearing(); if (isError) done.no(e); else done.ok(undefined); };
  // Antes de acabar hay que esperar a que se escriba todo lo que ya se ha leído. Cuántas microtareas se tarda es cosa de cada navegador: aquí, las de
  // Chromium.
  const flushed = (go) => {
    if (isHeld) { whenWritten = () => then(then(last, noop, noop), () => flushed(go)); return; }
    const seen = last, again = () => { if (seen === last && !isHeld) go(); else flushed(go); };
    if (!seen) go(); else then(isWriting ? then(seen, noop, noop) : resolved(undefined), again);
  };
  const end = (action, isError, e) => {
    if (isEnding) return;
    isEnding = true;
    const go = () => { if (!action) { finish(isError, e); return; } then(action(), () => finish(isError, e), (other) => finish(true, other)); };
    if (to.state === 'writable' && !S.isClosing(to)) flushed(go); else go();
  };
  const slowly = (p) => then(p, noop);
  const keep = (p) => { const done = () => { if (last === p) isWriting = false; }; last = p; isWriting = true; then(p, done, done); };
  /** Lo que ya se sabe al empezar se hace en la microtarea siguiente. */
  const later = (work) => then(resolved(undefined), work);
  if (signal) {
    const stop = () => {
      const { reason } = signal, actions = [];
      if (!preventAbort) actions.push(() => (to.state === 'writable' ? S.abortWritable(to, reason) : resolved(undefined)));
      if (!preventCancel) actions.push(() => (source.state === 'readable' ? cancelStream(source, reason) : resolved(undefined)));
      later(() => end(() => slowly(all(actions.map((f) => f()))), true, reason));
    };
    if (signal.aborted) { stop(); return done.promise; }
    stopHearing = faro.onAbort(signal, stop);
  }
  const closed = () => { if (preventClose) end(null, false); else end(() => slowly(S.isClosing(to) || to.state === 'closed' ? resolved(undefined) : to.state === 'errored' ? rejected(to.error) : S.closeWritable(to)), false); };
  const sourceFailed = (e) => { if (preventAbort) end(null, true, e); else end(() => slowly(S.abortWritable(to, e)), true, e); };
  const destinationFailed = (e) => { if (preventCancel) end(null, true, e); else end(() => cancelStream(source, e), true, e); };
  const watch = (state, own, promise, action) => { if (own.state === state) { isStarting = false; later(() => action(own.error)); } else if (state === 'errored') then(promise, noop, action); else then(promise, action, noop); };
  watch('errored', source, r.closed.promise, sourceFailed);
  watch('errored', to, w.closed.promise, destinationFailed);
  watch('closed', source, r.closed.promise, closed);
  if (S.isClosing(to) || to.state === 'closed') { isStarting = false; later(() => destinationFailed(new TypeError('Destination stream closed'))); }
  const step = () => {
    if (isEnding) return;
    if (to.state !== 'writable' || S.roomIn(to) <= 0) { then(w.ready.promise, step, noop); return; }
    let isNow = true, isHere = false;
    readChunk(r, {
      chunk(value) {
        // Escribir puede llamar a la página, que no debe ver el flujo a medio leer.
        isHeld = true;
        faro.queueMicrotask(() => { isHeld = false; if (w.stream) keep(S.writeTo(w, value)); if (whenWritten) whenWritten(); else if (!isNow) step(); else isHere = true; });
      },
      close: noop, error: noop,
    });
    isNow = false;
    if (isHere) step();
  };
  if (isStarting) step();
  return done.promise;
};
/** Todas las promesas, sin pasar por lo que la página haya hecho con `Promise.all`. */
const all = (list) => { const d = defer(); let left = list.length; if (!left) d.ok(undefined); for (const p of list) then(p, () => { if (--left === 0) d.ok(undefined); }, d.no); return d.promise; };

// ---------------------------------------------------------------------- `tee`

/** `ReadableStreamTee`. `copies` dice que la segunda rama no comparte los trozos con la primera. */
S.tee = (s, what, copies = false) => (s.controller.isBytes ? teeBytes(s, what) : teeDefault(s, what, copies));
const teeDefault = (s, what, copies) => {
  const r = newReader(s, what), ended = defer(), branches = [newStream(), newStream()], gone = [false, false], reasons = [undefined, undefined];
  let isReading = false, readsAgain = false;
  const pullNow = () => {
    if (isReading) { readsAgain = true; return; }
    isReading = true;
    readChunk(r, {
      chunk(value) {
        faro.queueMicrotask(() => {
          readsAgain = false;
          let second = value;
          if (copies && !gone[1]) try { second = structuredClone(value); } catch (e) { branches.forEach((b) => errorDefault(b.controller, e)); ended.ok(cancelStream(s, e)); return; }
          [value, second].forEach((v, i) => { if (!gone[i]) try { enqueue(branches[i].controller, v, ''); } catch { /* ya ha fallado esa rama */ } });
          isReading = false;
          if (readsAgain) pullNow();
        });
      },
      close() { isReading = false; branches.forEach((b, i) => { if (!gone[i] && canEnqueue(b.controller)) closeDefault(b.controller); }); if (!gone[0] || !gone[1]) ended.ok(undefined); },
      error() { isReading = false; },
    });
  };
  const cancel = (i) => (reason) => { gone[i] = true; reasons[i] = reason; if (gone[1 - i]) ended.ok(cancelStream(s, [...reasons])); return ended.promise; };
  branches.forEach((b, i) => setUp(b, { pull: pullNow, cancel: cancel(i) }, 1, () => 1));
  then(r.closed.promise, noop, (e) => { branches.forEach((b) => errorDefault(b.controller, e)); if (!gone[0] || !gone[1]) ended.ok(undefined); });
  return branches;
};
const teeBytes = (s, what) => {
  let r = newReader(s, what), isReading = false;
  const ended = defer(), branches = [newStream(), newStream()], gone = [false, false], reasons = [undefined, undefined], again = [false, false];
  const failAll = (e) => branches.forEach((b) => S.failBytes(b.controller, e));
  const follow = (own) => then(own.closed.promise, noop, (e) => { if (own !== r) return; failAll(e); if (!gone[0] || !gone[1]) ended.ok(undefined); });
  const next = () => { isReading = false; if (again[0]) pullBranch(0); else if (again[1]) pullBranch(1); };
  const copyOf = (view) => { const v = readView(view); return bytesAt(sliceBuffer(v.buffer, v.offset, v.offset + v.size), 0, v.size); };
  const lost = (e) => { failAll(e); ended.ok(cancelStream(s, e)); };
  const pullDefault = () => {
    if (r.intos) { release(r, ''); r = newReader(s, ''); follow(r); }
    readChunk(r, {
      chunk(value) {
        faro.queueMicrotask(() => {
          again[0] = again[1] = false;
          let second = value;
          if (!gone[0] && !gone[1]) try { second = copyOf(value); } catch (e) { lost(e); return; }
          if (!gone[0]) S.enqueueBytes(branches[0].controller, readView(value));
          if (!gone[1]) S.enqueueBytes(branches[1].controller, readView(second));
          next();
        });
      },
      close() {
        isReading = false;
        branches.forEach((b, i) => { if (!gone[i]) S.closeBytes(b.controller); });
        branches.forEach((b) => { if (b.controller.intos.length) S.respond(b.controller, 0); });
        if (!gone[0] || !gone[1]) ended.ok(undefined);
      },
      error() { isReading = false; },
    });
  };
  const pullInto = (view, i) => {
    if (r.reads) { release(r, ''); r = newByobReader(s, ''); follow(r); }
    const own = branches[i], other = branches[1 - i];
    readInto(r, readView(view), 1, {
      chunk(value) {
        faro.queueMicrotask(() => {
          again[0] = again[1] = false;
          if (!gone[1 - i]) {
            let copy;
            try { copy = copyOf(value); } catch (e) { lost(e); return; }
            if (!gone[i]) S.respondWithView(own.controller, readView(value));
            S.enqueueBytes(other.controller, readView(copy));
          } else if (!gone[i]) S.respondWithView(own.controller, readView(value));
          next();
        });
      },
      close(value) {
        isReading = false;
        if (!gone[i]) S.closeBytes(own.controller);
        if (!gone[1 - i]) S.closeBytes(other.controller);
        if (value !== undefined) { if (!gone[i]) S.respondWithView(own.controller, readView(value)); if (!gone[1 - i] && other.controller.intos.length) S.respond(other.controller, 0); }
        if (!gone[0] || !gone[1]) ended.ok(undefined);
      },
      error() { isReading = false; },
    });
  };
  const pullBranch = (i) => {
    if (isReading) { again[i] = true; return; }
    isReading = true;
    const request = S.currentRequest(branches[i].controller);
    if (request) pullInto(request.view, i); else pullDefault();
  };
  const cancel = (i) => (reason) => { gone[i] = true; reasons[i] = reason; if (gone[1 - i]) ended.ok(cancelStream(s, [...reasons])); return ended.promise; };
  branches.forEach((b, i) => setUpBytes(b, { pull: () => pullBranch(i), cancel: cancel(i) }, 0, undefined));
  follow(r);
  return branches;
};

// ---------------------------------------------------------------------- `ReadableStream.from`

/** `ReadableStreamFromIterable`. */
S.fromIterable = (source, what) => {
  if (source === null || source === undefined) throw new TypeError(`${what}The provided value is not iterable`);
  let method = source[Symbol.asyncIterator], isAsync = true;
  if (method === undefined || method === null) { method = source[Symbol.iterator]; isAsync = false; }
  if (typeof method !== 'function') throw new TypeError(`${what}The provided value is not ${method === undefined || method === null ? 'iterable' : 'a function'}`);
  const it = Reflect.apply(method, source, []);
  if (!isObject(it)) throw new TypeError(`${what}The iterator is not an object`);
  const { next } = it, s = newStream(), check = (o) => { if (!isObject(o)) throw new TypeError('The iterator result is not an object'); return o; };
  // Con uno corriente también se esperan los valores, como hace `for await`.
  setUp(s, {
    pull() { return then(resolved(Reflect.apply(next, it, [])), (o) => { if (check(o).done) { closeDefault(s.controller); return undefined; } if (isAsync) { enqueue(s.controller, o.value, ''); return undefined; } return then(resolved(o.value), (v) => enqueue(s.controller, v, '')); }); },
    cancel(reason) { const f = it.return; if (f === undefined || f === null) return undefined; if (typeof f !== 'function') throw new TypeError('The iterator\'s return property is not a function'); return then(resolved(Reflect.apply(f, it, [reason])), (o) => { check(o); }); },
  }, 0, () => 1);
  return s;
};

// ---------------------------------------------------------------------- `TransformStream`

let transformOf, controllerOf, join;
const joined = Symbol('ya hecho');
class TransformStream {
  #s = { readable: null, writable: null, controller: null, isFull: undefined, change: null };
  static {
    transformOf = (x) => (isObject(x) && #s in x ? x.#s : null);
    join = (readable, writable) => { const x = new TransformStream(joined); x.#s.readable = readable; x.#s.writable = writable; return x; };
  }
  constructor(transformer = undefined, writableStrategy = undefined, readableStrategy = undefined) {
    if (transformer === joined) return;
    if (transformer === made) { setUpTransform(this.#s, writableStrategy, 1, () => 1, 0, () => 1); return; }
    const what = making('TransformStream'), from = underlying(transformer, what), plain = (v) => (v === undefined || v === null ? {} : Object(v));
    const own = algorithms(from, 'transformer', ['cancel', 'flush', 'start', 'transform'], what);
    if (from.readableType !== undefined) throw new RangeError(`${what}Invalid readableType was specified`);
    if (from.writableType !== undefined) throw new RangeError(`${what}Invalid writableType was specified`);
    writableStrategy = plain(writableStrategy);
    readableStrategy = plain(readableStrategy);
    const readSize = sizer(readableStrategy, what), readMost = highWaterMark(readableStrategy, 0, what), writeSize = sizer(writableStrategy, what), writeMost = highWaterMark(writableStrategy, 1, what);
    setUpTransform(this.#s, own, writeMost, writeSize, readMost, readSize);
  }
  get readable() { return (transformOf(this) ?? illegal()).readable.self; }
  get writable() { return (transformOf(this) ?? illegal()).writable.self; }
}
/** `InitializeTransformStream` y lo que va detrás. */
const setUpTransform = (t, own, writeMost, writeSize, readMost, readSize) => {
  const start = defer(), c = { self: null, stream: t, own, finishing: null };
  c.self = new TransformStreamDefaultController(made, c);
  t.controller = c;
  t.writable = S.newWritable();
  S.wrapWritable(t.writable);
  t.readable = newStream();
  wrapStream(t.readable);
  t.change = defer();
  const transform = (chunk) => then(promised(own.transform ?? ((v) => c.self.enqueue(v)), chunk, c.self), noop, (e) => { failTransform(t, e); throw e; });
  S.setUpWritable(t.writable, {
    start: () => start.promise,
    write: (chunk) => {
      if (!t.isFull) return transform(chunk);
      return then(t.change.promise, () => { if (t.writable.state === 'erroring') throw t.writable.error; return transform(chunk); });
    },
    abort: (reason) => finishing(c, own.cancel && (() => promised(own.cancel, reason)), () => {
      if (t.readable.state === 'errored') throw t.readable.error;
      errorDefault(t.readable.controller, reason);
    }, (e) => errorDefault(t.readable.controller, e)),
    close: () => finishing(c, () => promised(own.flush ?? noop, c.self), () => {
      if (t.readable.state === 'errored') throw t.readable.error;
      if (canEnqueue(t.readable.controller)) closeDefault(t.readable.controller);
    }, (e) => errorDefault(t.readable.controller, e)),
  }, writeMost, writeSize);
  setUp(t.readable, {
    start: () => start.promise,
    pull: () => { setFull(t, false); return t.change.promise; },
    cancel: (reason) => finishing(c, own.cancel && (() => promised(own.cancel, reason)), () => {
      if (t.writable.state === 'errored') throw t.writable.error;
      S.failWritable(t.writable, reason);
      release_(t);
    }, (e) => { S.failWritable(t.writable, e); release_(t); }),
  }, readMost, readSize);
  setFull(t, true);
  start.ok(resolved(own.start?.(c.self)));
};
/** Lo último que se le pide a quien transforma, que es una sola cosa. */
const finishing = (c, work, ok, failed) => {
  if (c.finishing) return c.finishing.promise;
  if (!work) {
    c.finishing = resolved_;
    drop(c);
    try { ok(); return resolved_.promise; } catch (e) { return rejected(e); }
  }
  const d = c.finishing = defer(), p = work();
  quiet(d.promise);
  drop(c);
  then(p, () => { try { ok(); d.ok(undefined); } catch (e) { d.no(e); } }, (e) => { failed(e); d.no(e); });
  return d.promise;
};
const resolved_ = { promise: resolved(undefined) };
const drop = (c) => { c.own = null; };
const setFull = (t, isFull) => { t.change?.ok(undefined); t.change = defer(); t.isFull = isFull; };
const release_ = (t) => { if (t.isFull) setFull(t, false); };
const failTransform = (t, e) => { errorDefault(t.readable.controller, e); failWriting(t, e); };
/** `TransformStreamErrorWritableAndUnblockWrite`. */
const failWriting = (t, e) => { drop(t.controller); S.failWritable(t.writable, e); release_(t); };

class TransformStreamDefaultController {
  #s;
  static { controllerOf = (x) => (isObject(x) && #s in x ? x.#s : null); }
  constructor(key, c) { if (key !== made) throw new TypeError(`${making('TransformStreamDefaultController')}Illegal constructor`); this.#s = c; }
  get desiredSize() { return S.room((controllerOf(this) ?? illegal()).stream.readable.controller); }
  enqueue(chunk = undefined) {
    const { stream: t } = controllerOf(this) ?? illegal(), c = t.readable.controller, what = on('enqueue', 'TransformStreamDefaultController');
    try { enqueue(c, chunk, what); } catch (e) { if (t.readable.state === 'errored' && canFail(t)) failWriting(t, e); throw e; }
    const isFull = !c.wantsMore();
    if (isFull !== t.isFull) setFull(t, true);
  }
  error(reason = undefined) { failTransform((controllerOf(this) ?? illegal()).stream, reason); }
  terminate() {
    const { stream: t } = controllerOf(this) ?? illegal();
    if (canEnqueue(t.readable.controller)) closeDefault(t.readable.controller);
    failWriting(t, new TypeError('The transform stream has been terminated'));
  }
}
const canFail = (t) => t.writable.state === 'writable';

// ---------------------------------------------------------------------- los que se van a otra parte

// Un flujo no se puede copiar: aquí se queda vertiéndose en un puerto, y allí se hace uno nuevo que lo lee. Cada mensaje es de qué va y, detrás, el valor.
const send = (id, kind, value) => {
  const out = new List();
  out.push(kind);
  if (kind === 'chunk' || kind === 'error') { const all = faro.flat(faro.pack(value, '')); for (let i = 0; i < all.length; i++) out.push(all[i]); }
  faro.postToPort(id, out);
};
/** Lo mismo. Si el valor no se puede copiar, al otro lado le llega por qué. */
const sendValue = (id, kind, value) => { try { send(id, kind, value); } catch (e) { send(id, 'error', e); throw e; } };
const valueIn = (list) => { const rest = new List(); for (let i = 1; i < list.length; i++) rest.push(list[i]); return faro.unpack(faro.unflat(rest))[0]; };
/** Hace que un flujo lea lo que llega por un puerto. */
const readFrom = (s, id) => {
  setUp(s, { pull() { send(id, 'pull'); }, cancel(reason) { try { sendValue(id, 'error', reason); } finally { faro.stopListening(id); } } }, 0, () => 1);
  faro.listen(id, (list) => {
    if (list[0] === 'chunk') { if (canEnqueue(s.controller)) enqueue(s.controller, valueIn(list), ''); return; }
    if (list[0] === 'close') { if (canEnqueue(s.controller)) closeDefault(s.controller); } else if (list[0] === 'error') errorDefault(s.controller, valueIn(list)); else return;
    faro.stopListening(id);
  });
};
/** Hace que lo que se escribe en un flujo salga por un puerto, según lo van pidiendo. */
const writeInto = (s, id) => {
  let asked = defer();
  const free = () => { asked?.ok(undefined); asked = null; };
  S.setUpWritable(s, {
    write: (chunk) => then(asked ? asked.promise : resolved(undefined), () => { asked = defer(); try { sendValue(id, 'chunk', chunk); } catch (e) { faro.stopListening(id); throw e; } }),
    close() { send(id, 'close'); faro.stopListening(id); },
    abort(reason) { try { sendValue(id, 'error', reason); } finally { faro.stopListening(id); } },
  }, 1, () => 1);
  faro.listen(id, (list) => { if (list[0] === 'error') { S.failWritable(s, valueIn(list)); faro.stopListening(id); } if (list[0] === 'pull' || list[0] === 'error') free(); });
};
const WHOLE = { preventAbort: false, preventCancel: false, preventClose: false, signal: undefined };
S.transformOf = (x) => transformOf(x);
S.sendReadable = (s) => { const [here, there] = faro.newPorts(), out = S.newWritable(); writeInto(out, here); quiet(S.pipe(s, out, WHOLE)); return there; };
S.sendWritable = (s) => { const [here, there] = faro.newPorts(), from = newStream(); readFrom(from, here); quiet(S.pipe(from, s, WHOLE)); return there; };
S.receiveReadable = (id) => { const s = newStream(); readFrom(s, id); return wrapStream(s); };
S.receiveWritable = (id) => { const s = S.newWritable(), x = S.wrapWritable(s); writeInto(s, id); return x; };
S.receiveTransform = (from, to) => join(S.streamOf(S.receiveReadable(from)), S.writableOf(S.receiveWritable(to)));

// ---------------------------------------------------------------------- estrategias

const strategy = (name, size) => {
  const read = (x, find) => find(x) ?? illegal();
  let find;
  const C = { [name]: class {
    #most;
    static { find = (x) => (isObject(x) && #most in x ? { most: x.#most } : null); }
    constructor(init) {
      const what = making(name);
      need(arguments, 1, what);
      const { highWaterMark: most } = dictionary(init, 'QueuingStrategyInit', what);
      if (most === undefined) throw new TypeError(`${what}Failed to read the 'highWaterMark' property from 'QueuingStrategyInit': Required member is undefined.`);
      this.#most = Number(most);
    }
    get highWaterMark() { return read(this, find).most; }
    get size() { read(this, find); return size; }
  } }[name];
  return C;
};
publish(TransformStream, TransformStreamDefaultController, strategy('ByteLengthQueuingStrategy', { size: (chunk) => { if (chunk === undefined || chunk === null) throw new TypeError('Cannot convert undefined or null to object'); return chunk.byteLength; } }.size), strategy('CountQueuingStrategy', { size: () => 1 }.size));

/** Un par de flujos que transforma lo que pasa, para las clases que no enseñan nada más. */
S.pair = (own) => new TransformStream(made, own);
/** Se cumple cuando quien lee pide más, o cuando ya no va a pedirlo. */
S.relief = (x) => { const { stream: t } = controllerOf(x); return t.isFull ? t.change.promise : resolved(undefined); };
