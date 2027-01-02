// Media Source Extensions: la página trae el vídeo por trozos y decide de qué calidad es cada uno. Es lo que usan casi todas las webs de vídeo.
const G = globalThis, { expose } = faro;
const inside = Symbol('dentro'), sources = new Map();
/** Lo que usan de una fuente sus trozos y el elemento que la lleva. */
const within = (source) => faro.need(source, 'MediaSource');
const no = (name, text) => faro.fail(name, text);

class SourceBufferList extends EventTarget {
  #all;
  constructor(key, all) { if (key !== inside) throw new TypeError('Illegal constructor'); super(); this.#all = all; }
  get length() { return this.#all.length; }
  [Symbol.iterator]() { return this.#all[Symbol.iterator](); }
  /** Pone cada uno en su número. */
  [inside](old) { for (let i = 0; i < Math.max(old, this.#all.length); i++) if (i < this.#all.length) this[i] = this.#all[i]; else delete this[i]; }
}
faro.handlers(SourceBufferList.prototype, ['addsourcebuffer', 'removesourcebuffer']);

/** Si un trozo ya ha dicho de qué es el vídeo. */
let isReady;
class SourceBuffer extends EventTarget {
  #media; #id; #updating = false; #offset = 0; #from = 0; #to = Infinity; #mode = 'segments'; #turn = 0; #hasHeader = false;
  static { isReady = (b) => b.#hasHeader; }
  constructor(key, media, id) {
    if (key !== inside) throw new TypeError('Illegal constructor');
    super(); this.#media = media; this.#id = id;
  }
  #check(what, isFree = true) {
    if (this.#id === null || !within(this.#media).element) no('InvalidStateError', `Failed to ${what} on 'SourceBuffer': This SourceBuffer has been removed from the parent media source.`);
    if (isFree && this.#updating) no('InvalidStateError', `Failed to ${what} on 'SourceBuffer': This SourceBuffer is still processing an 'appendBuffer' or 'remove' operation.`);
    return within(this.#media);
  }
  get updating() { return this.#updating; }
  get mode() { return this.#mode; }
  set mode(v) { if (v !== 'segments' && v !== 'sequence') return; const m = this.#check("set the 'mode' property"); m.reopen(); this.#mode = v; if (v === 'sequence') faro.feedChange(m.element, this.#id, 'group'); }
  get timestampOffset() { return this.#offset; }
  set timestampOffset(v) { v = Number(v); if (!Number.isFinite(v)) throw new TypeError("Failed to set the 'timestampOffset' property on 'SourceBuffer': The provided double value is non-finite."); const m = this.#check("set the 'timestampOffset' property"); m.reopen(); this.#offset = v; if (this.#mode === 'sequence') faro.feedChange(m.element, this.#id, 'group'); }
  get appendWindowStart() { return this.#from; }
  set appendWindowStart(v) { this.#check("set the 'appendWindowStart' property"); v = Number(v); if (!(v >= 0 && v < this.#to)) throw new TypeError("Failed to set the 'appendWindowStart' property on 'SourceBuffer': The value provided is outside the range."); this.#from = v; }
  get appendWindowEnd() { return this.#to; }
  set appendWindowEnd(v) { this.#check("set the 'appendWindowEnd' property"); v = Number(v); if (!(v > this.#from)) throw new TypeError("Failed to set the 'appendWindowEnd' property on 'SourceBuffer': The value provided is outside the range."); this.#to = v; }
  get buffered() { const { element } = this.#check("read the 'buffered' property", false); return new G.TimeRanges(faro.feedRanges(element, this.#id) ?? []); }
  #work(work) {
    const turn = ++this.#turn;
    this.#updating = true;
    faro.queueTask(() => faro.fire(this, 'updatestart'));
    faro.queueTask(() => {
      if (this.#turn !== turn || !this.#updating) return;
      const isFine = work();
      this.#updating = false;
      if (isFine) { faro.fire(this, 'update'); faro.fire(this, 'updateend'); } else { faro.fire(this, 'error'); faro.fire(this, 'updateend'); }
    });
  }
  appendBuffer(data) {
    if (!(data instanceof ArrayBuffer) && !ArrayBuffer.isView(data)) throw new TypeError("Failed to execute 'appendBuffer' on 'SourceBuffer': parameter 1 is not of type 'ArrayBuffer'.");
    const m = this.#check("execute 'appendBuffer'"), { element } = m;
    if (element.error) no('InvalidStateError', "Failed to execute 'appendBuffer' on 'SourceBuffer': The HTMLMediaElement.error attribute is not null.");
    m.reopen();
    // Se copia ya: la página puede volver a usar la memoria en cuanto esto vuelva. Y si no cabe hay que decirlo ahora.
    const done = faro.feedAppend(element, this.#id, faro.bytesOf(data), this.#offset, this.#from, Math.min(this.#to, 4e9), this.#mode === 'sequence');
    if (done?.[0] === 'full') no('QuotaExceededError', "Failed to execute 'appendBuffer' on 'SourceBuffer': The SourceBuffer is full, and cannot free space to append additional buffers.");
    this.#work(() => {
      if (!done || done[0] !== null) { this.#updating = false; m.finish('decode', done?.[0] ?? ''); return false; }
      const [, hasHeader, duration, end, offset] = done;
      if (this.#mode === 'sequence') this.#offset = offset;
      if (hasHeader) { this.#hasHeader = true; m.header(duration); }
      m.reach(end);
      return true;
    });
  }
  abort() {
    if (this.#id === null) this.#check("execute 'abort'", false);
    if (this.#media.readyState !== 'open') no('InvalidStateError', "Failed to execute 'abort' on 'SourceBuffer': The parent media source's readyState is not 'open'.");
    const { element } = within(this.#media);
    if (this.#updating) { this.#turn++; this.#updating = false; faro.queueTask(() => { faro.fire(this, 'abort'); faro.fire(this, 'updateend'); }); }
    faro.feedChange(element, this.#id, 'abort'); this.#from = 0; this.#to = Infinity;
  }
  remove(from, to) {
    from = Number(from); to = Number(to);
    const m = this.#check("execute 'remove'"), { duration } = this.#media;
    if (!(from >= 0) || Number.isNaN(duration) || from > duration) throw new TypeError(`Failed to execute 'remove' on 'SourceBuffer': The start provided (${from}) is outside the range [0, ${duration}].`);
    if (!(to > from)) throw new TypeError(`Failed to execute 'remove' on 'SourceBuffer': The end value provided (${to}) must be greater than the start value provided (${from}).`);
    m.reopen();
    this.#work(() => { faro.feedCut(m.element, this.#id, from, Math.min(to, 4e9)); return true; });
  }
  changeType(type) {
    if (!type) throw new TypeError("Failed to execute 'changeType' on 'SourceBuffer': The type provided is empty.");
    const m = this.#check("execute 'changeType'");
    if (!MediaSource.isTypeSupported(type)) no('NotSupportedError', `Failed to execute 'changeType' on 'SourceBuffer': The type provided ('${type}') is not supported.`);
    m.reopen(); faro.feedChange(m.element, this.#id, 'type');
  }
  [inside]() { this.#id = null; this.#turn++; if (this.#updating) { this.#updating = false; faro.fire(this, 'abort'); faro.fire(this, 'updateend'); } }
}
faro.handlers(SourceBuffer.prototype, ['updatestart', 'update', 'updateend', 'error', 'abort']);

class MediaSource extends EventTarget {
  #state = 'closed'; #duration = NaN; #all = []; #used = []; #isReady = false;
  #list = new SourceBufferList(inside, this.#all); #active = new SourceBufferList(inside, this.#used); #link = null;
  constructor() {
    super();
    const own = this;
    faro.store(this, 'MediaSource', {
      element: null,
      /** Seguir metiendo cosas después de `endOfStream()` vuelve a abrirla. */
      reopen() { if (own.#state === 'ended') { own.#state = 'open'; own.#tell(); faro.queueTask(() => faro.fire(own, 'sourceopen')); } },
      header(duration) {
        if (Number.isNaN(own.#duration)) { own.#duration = duration ?? Infinity; own.#link.duration(); }
        const used = own.#all.filter(isReady), old = own.#used.length;
        if (used.length !== old) { own.#used.splice(0, old, ...used); own.#active[inside](old); faro.fire(own.#active, 'addsourcebuffer'); }
        const isFirst = !own.#isReady && used.length === own.#all.length;
        if (isFirst) own.#isReady = true;
        own.#tell();
        if (isFirst) own.#link.metadata();
      },
      reach(end) { if (end > own.#duration) { own.#duration = end; own.#tell(); own.#link.duration(); } },
      finish(why, text) { own.#finish(why, text); },
    });
  }
  #tell() { faro.feedState(within(this).element, this.#duration, this.#state === 'ended', this.#isReady); }
  canAttach() { return this.#state === 'closed'; }
  attach(element, link) {
    within(this).element = element; this.#link = link;
    faro.queueTask(() => { if (within(this).element === element) { this.#state = 'open'; faro.fire(this, 'sourceopen'); } });
  }
  detach() {
    const old = this.#all.length, used = this.#used.length;
    within(this).element = null; this.#state = 'closed'; this.#duration = NaN; this.#isReady = false;
    for (const b of this.#all.splice(0)) b[inside]();
    this.#used.splice(0); this.#list[inside](old); this.#active[inside](used);
    faro.queueTask(() => faro.fire(this, 'sourceclose'));
  }
  get readyState() { return this.#state; } get sourceBuffers() { return this.#list; } get activeSourceBuffers() { return this.#active; }
  get duration() { return this.#state === 'closed' ? NaN : this.#duration; }
  set duration(v) {
    v = Number(v);
    if (Number.isNaN(v) || v < 0) throw new TypeError("Failed to set the 'duration' property on 'MediaSource': The value provided is invalid.");
    if (this.#state !== 'open') no('InvalidStateError', "Failed to set the 'duration' property on 'MediaSource': The MediaSource's readyState is not 'open'.");
    if (this.#all.some((b) => b.updating)) no('InvalidStateError', "Failed to set the 'duration' property on 'MediaSource': The 'updating' attribute is true on one or more of this MediaSource's SourceBuffers.");
    if (v === this.#duration) return;
    if (v < this.#end()) no('InvalidStateError', "Failed to set the 'duration' property on 'MediaSource': Setting duration below highest presentation timestamp of any buffered coded frames is disallowed. Instead, first do asynchronous remove(newDuration, oldDuration) on all sourceBuffers, where newDuration < oldDuration.");
    this.#duration = v; this.#tell(); this.#link.duration();
    if (this.#link.now() > v) this.#link.seek(v);
  }
  addSourceBuffer(type) {
    type = String(type);
    if (!type) throw new TypeError("Failed to execute 'addSourceBuffer' on 'MediaSource': The type provided is empty.");
    if (!MediaSource.isTypeSupported(type)) no('NotSupportedError', `Failed to execute 'addSourceBuffer' on 'MediaSource': The type provided ('${type}') is unsupported.`);
    if (this.#state !== 'open') no('InvalidStateError', "Failed to execute 'addSourceBuffer' on 'MediaSource': The MediaSource's readyState is not 'open'.");
    if (this.#isReady || this.#all.length >= 2) no('QuotaExceededError', "Failed to execute 'addSourceBuffer' on 'MediaSource': This MediaSource has reached the limit of SourceBuffer objects it can handle. No additional SourceBuffer objects may be added.");
    const b = new SourceBuffer(inside, this, faro.feedAdd(within(this).element));
    this.#all.push(b); this.#list[inside](0); faro.queueTask(() => faro.fire(this.#list, 'addsourcebuffer'));
    return b;
  }
  removeSourceBuffer(b) {
    const at = this.#all.indexOf(b), old = this.#all.length;
    if (at < 0) no('NotFoundError', "Failed to execute 'removeSourceBuffer' on 'MediaSource': The SourceBuffer provided is not contained in this MediaSource.");
    b[inside](); this.#all.splice(at, 1); this.#list[inside](old); faro.queueTask(() => faro.fire(this.#list, 'removesourcebuffer'));
    const used = this.#used.indexOf(b), count = this.#used.length;
    if (used >= 0) { this.#used.splice(used, 1); this.#active[inside](count); faro.queueTask(() => faro.fire(this.#active, 'removesourcebuffer')); }
  }
  endOfStream(why) {
    if (why !== undefined && why !== 'network' && why !== 'decode') throw new TypeError(`Failed to execute 'endOfStream' on 'MediaSource': The provided value '${why}' is not a valid enum value of type EndOfStreamError.`);
    if (this.#state !== 'open') no('InvalidStateError', "Failed to execute 'endOfStream' on 'MediaSource': The MediaSource's readyState is not 'open'.");
    if (this.#all.some((b) => b.updating)) no('InvalidStateError', "Failed to execute 'endOfStream' on 'MediaSource': The 'updating' attribute is true on one or more of this MediaSource's SourceBuffers.");
    this.#finish(why, '');
  }
  /** Hasta cuándo llega lo que se tiene. */
  #end() { return Math.max(0, ...this.#all.map((b) => { const r = b.buffered; return r.length ? r.end(r.length - 1) : 0; })); }
  #finish(why, text) {
    if (this.#state !== 'open') return;
    this.#state = 'ended'; faro.queueTask(() => faro.fire(this, 'sourceended'));
    if (why) { this.#link.fail(why === 'network' ? 2 : 3, `CHUNK_DEMUXER_ERROR_APPEND_FAILED: ${text}`); return; }
    const end = this.#end();
    if (this.#isReady && end !== this.#duration) { this.#duration = end; this.#tell(); this.#link.duration(); } else this.#tell();
  }
  setLiveSeekableRange() {} clearLiveSeekableRange() {}
  static isTypeSupported(type) { return faro.canPlay(String(type)) === 'probably'; }
}
Object.defineProperty(MediaSource, 'canConstructInDedicatedWorker', { value: false, enumerable: true });
faro.handlers(MediaSource.prototype, ['sourceopen', 'sourceended', 'sourceclose']);
for (const name of ['canAttach', 'attach', 'detach']) Object.defineProperty(MediaSource.prototype, name, { enumerable: false });
expose(SourceBufferList, SourceBuffer, MediaSource);

// `URL.createObjectURL` da también direcciones para esto.
const { blobUrl, forgetBlob } = faro;
faro.blobUrl = (v) => { if (!(v instanceof MediaSource)) return blobUrl(v); const url = blobUrl(new Blob([])); forgetBlob(url); sources.set(url, v); return url; };
faro.forgetBlob = (url) => sources.delete(url) || forgetBlob(url);
faro.mediaSourceOf = (url) => sources.get(url) ?? null;
