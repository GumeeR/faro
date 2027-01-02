// <video> y <audio>. Reproducir es cosa de Rust; aquí está lo que ve la página: en qué estado está cada uno y qué sucesos se cuentan, en el orden que dice
// HTML §4.8.11.
const G = globalThis, { expose } = faro;
const EMPTY = 0, IDLE = 1, LOADING = 2, NO_SOURCE = 3;

class TimeRanges {
  #list;
  constructor(list = []) { this.#list = list; }
  get length() { return this.#list.length / 2; }
  #at(i, side, name) {
    i = Math.trunc(i) || 0;
    if (i < 0 || i >= this.length) faro.fail('IndexSizeError', `Failed to execute '${name}' on 'TimeRanges': The index provided (${i}) is greater than or equal to the maximum bound (${this.length}).`);
    return this.#list[i * 2 + side];
  }
  start(i) { return this.#at(i, 0, 'start'); } end(i) { return this.#at(i, 1, 'end'); }
}
const Trouble = faro.dataClass('MediaError', ['code', 'message']);
faro.constants(Trouble.class, { MEDIA_ERR_ABORTED: 1, MEDIA_ERR_NETWORK: 2, MEDIA_ERR_DECODE: 3, MEDIA_ERR_SRC_NOT_SUPPORTED: 4 });
expose(TimeRanges);

// ---------------------------------------------------------------------- el estado de cada uno

const states = new WeakMap();
/** Los que están sonando, buscando o cargando tienen algo que contar, y no se pierden aunque la página los suelte. Lo que trae ella no cuenta como carga. */
const busy = new Set();
const cling = (e) => {
  const s = of(e), isLoading = !s.source && s.net === LOADING && s.ready < 4;
  if (s.isOpen && (isLoading || s.seeking || (!s.paused && !s.ended))) busy.add(e); else busy.delete(e);
};
const of = (e) => {
  let s = states.get(e);
  if (!s) {
    s = { net: EMPTY, ready: 0, paused: true, ended: false, seeking: false, rate: 1, defaultRate: 1, volume: 1, muted: e.hasAttribute('muted'), error: null, src: '', object: null,
      waiting: [], autoplaying: true, turn: 0, info: null, isOpen: false, start: 0, told: 0, moved: 0, bar: null, played: [], from: null, hasLoaded: false };
    states.set(e, s);
  }
  return s;
};
const later = (e, name) => { const { turn } = of(e); faro.queueTask(() => { if (of(e).turn === turn || name === 'emptied' || name === 'abort' || name === 'ratechange') faro.fire(e, name); }); };
const settle = (s, error) => { const all = s.waiting; s.waiting = []; for (const [yes, no] of all) error ? no(error) : yes(); };
const sync = (e) => {
  const s = of(e);
  cling(e);
  if (s.isOpen) faro.mediaSet(e, !s.paused, s.rate, s.muted ? 0 : s.volume);
  bar(e);
};
const now = (e) => { const s = of(e); if (!s.isOpen || s.ready === 0) return s.start; const t = faro.mediaTime(e) ?? 0, end = s.info?.[2]; return end > 0 && t > end ? end : t; };
/** Lo que se ha visto seguido, para `played`. */
const mark = (e) => { const s = of(e); if (s.from !== null) { const t = now(e); if (t > s.from) s.played.push([s.from, t]); s.from = null; } if (!s.paused && s.ready >= 3 && !s.seeking && !s.ended) s.from = now(e); };
const joined = (list) => {
  const out = [];
  for (const [a, b] of [...list].sort((x, y) => x[0] - y[0])) if (out.length && a <= out.at(-1) + 0.05) out[out.length - 1] = Math.max(out.at(-1), b); else out.push(a, b);
  return out;
};
/** Sin que la persona haya tocado nada, una página no puede ponerse a sonar. */
const mayPlay = (e) => { const s = of(e); return s.muted || s.volume === 0 || faro.wasActivated() || (s.info !== null && !s.info[4]); };

// ---------------------------------------------------------------------- cargar

const close = (e) => { const s = of(e); if (s.isOpen) { s.isOpen = false; faro.mediaClose(e); } const { source: fed } = s; s.source = null; if (fed?.detach) fed.detach(); cling(e); };
const load = (e) => {
  const s = of(e);
  settle(s, new DOMException('The play() request was interrupted by a new load request. https://goo.gl/LdLk22', 'AbortError'));
  if (s.net === LOADING || s.net === IDLE) later(e, 'abort');
  const wasUsed = s.net !== EMPTY;
  s.turn++; close(e);
  if (wasUsed) {
    later(e, 'emptied');
    s.paused = true;
    if (s.rate !== s.defaultRate) later(e, 'ratechange');
  }
  Object.assign(s, { net: NO_SOURCE, ready: 0, ended: false, seeking: false, error: null, autoplaying: true, rate: s.defaultRate, info: null, start: 0, told: 0, played: [], from: null, src: '', hasLoaded: false, known: 0, child: null });
  select(e);
};
const select = (e) => {
  const s = of(e), { turn } = s;
  s.net = NO_SOURCE;
  // Lo que falta del guion todavía puede añadir de dónde sacarlo.
  faro.queueTask(() => {
    if (s.turn !== turn) return;
    if (s.object) { s.net = LOADING; later(e, 'loadstart'); attach(e, s.object); return; }
    if (e.hasAttribute('src')) {
      s.net = LOADING; later(e, 'loadstart');
      open(e, e.getAttribute('src').trim(), null);
      return;
    }
    const first = [...e.children].find((c) => c.localName === 'source');
    if (!first) { s.net = EMPTY; return; }
    s.net = LOADING; later(e, 'loadstart');
    attempt(e, first);
  });
};
/** Prueba un `<source>`; si no vale, el siguiente. */
const attempt = (e, source) => {
  const s = of(e), { turn } = s, src = source.getAttribute('src')?.trim(), type = source.getAttribute('type');
  s.child = source;
  if (src && !(type && e.canPlayType(type) === '')) { open(e, src, source); return; }
  faro.queueTask(() => { faro.fire(source, 'error'); if (s.turn === turn) next(e, source); });
};
const next = (e, source) => {
  let n = source.nextElementSibling;
  while (n && n.localName !== 'source') n = n.nextElementSibling;
  if (n) attempt(e, n); else { of(e).net = NO_SOURCE; of(e).child = source; settle(of(e), new DOMException('Failed to load because no supported source was found.', 'NotSupportedError')); bar(e); }
};
const open = (e, src, source) => {
  const s = of(e), parts = src ? faro.url(src, faro.baseUrl()) : null;
  s.src = parts ? parts[0] : src;
  if (!parts) { fail(e, 4, 'MEDIA_ELEMENT_ERROR: Empty src attribute'); return; }
  const media = faro.mediaSourceOf?.(parts[0]);
  if (media) { attach(e, media); return; }
  if (e.preload === 'none' && !e.autoplay && s.paused) { s.net = IDLE; s.isPending = () => begin(e); later(e, 'suspend'); return; }
  begin(e);
};
/** Los datos los va a traer la página. */
const attach = (e, media) => {
  const s = of(e);
  s.isOpen = media.canAttach() && faro.mediaFeed(e);
  if (!s.isOpen) { fail(e, 4, 'MEDIA_ELEMENT_ERROR: Unable to attach MediaSource'); return; }
  s.source = media; sync(e); media.attach(e, {
    metadata() { hear(e, 'metadata'); if (s.known) set(e, s.known); }, duration() { if (s.info) hear(e, 'duration'); }, now: () => now(e),
    fail: (code, why) => fail(e, code, why), seek: (at) => { if (s.ready > 0) go(e, at); },
  });
};
const begin = (e) => {
  const s = of(e); s.isPending = null; s.net = LOADING;
  s.isOpen = faro.mediaOpen(e, s.src);
  if (s.isOpen) sync(e); else fail(e, 4, 'MEDIA_ELEMENT_ERROR: Format error');
};
const refuse = (e, code, why) => {
  const s = of(e), { turn } = s;
  close(e); s.error = faro.record(Trouble.prototype, Trouble.brand, code, why); s.net = code === 4 ? NO_SOURCE : IDLE;
  faro.queueTask(() => { if (s.turn !== turn) return; faro.fire(e, 'error'); settle(s, new DOMException('Failed to load because no supported source was found.', 'NotSupportedError')); });
  bar(e);
};
const fail = (e, code, why) => {
  const s = of(e);
  if (s.ready === 0 && s.child && !e.hasAttribute('src') && !s.object) {
    const { child: source, turn } = s; close(e);
    faro.queueTask(() => { faro.fire(source, 'error'); if (s.turn === turn) next(e, source); });
  } else refuse(e, s.ready === 0 ? 4 : code, why);
};

// ---------------------------------------------------------------------- lo que cuenta el reproductor

/** Pone lo que ya se puede hacer y encola lo que hay que contar. */
const set = (e, ready) => {
  const s = of(e), old = s.ready;
  if (ready === old || (ready > 0 && !s.info)) return;
  s.ready = ready;
  if (ready >= 2 && !s.hasLoaded) { s.hasLoaded = true; later(e, 'loadeddata'); }
  if (ready < 3 && old >= 3 && !s.paused && !s.ended && !s.seeking) { later(e, 'timeupdate'); later(e, 'waiting'); }
  if (ready >= 3 && old < 3) {
    later(e, 'canplay');
    if (!s.paused) { later(e, 'playing'); soon(e); }
  }
  if (ready === 4) {
    if (s.autoplaying && s.paused && e.hasAttribute('autoplay') && mayPlay(e)) { s.paused = false; sync(e); later(e, 'play'); later(e, 'playing'); soon(e); }
    later(e, 'canplaythrough');
  }
  mark(e); bar(e);
};
/** Cumple lo que prometió `play()`, cuando se haya contado lo de antes. */
const soon = (e) => { const s = of(e), { turn } = s; faro.queueTask(() => { if (s.turn === turn) settle(s); }); };
const hear = (e, kind, a, b) => {
  const s = of(e);
  if (!s.isOpen) return;
  switch (kind) {
    case 'metadata': {
      const old = s.info; s.info = faro.mediaInfo(e);
      if (s.ready > 0) { if (old && (old[0] !== s.info[0] || old[1] !== s.info[1])) later(e, 'resize'); break; }
      s.ready = 1;
      later(e, 'durationchange'); if (e.localName === 'video' && s.info[0]) later(e, 'resize'); later(e, 'loadedmetadata');
      if (s.start > 0) go(e, s.start);
      break;
    }
    case 'size': if (s.info) { s.info = faro.mediaInfo(e); later(e, 'resize'); } break;
    case 'duration': s.info = faro.mediaInfo(e); if (s.info) later(e, 'durationchange'); break;
    // Hasta que no se llega, lo que se pueda ver allí todavía no cuenta.
    case 'ready': s.known = a; if (s.seeking) s.next = a; else set(e, a); break;
    case 'tick': if (!s.paused) { later(e, 'timeupdate'); faro.updateCues(e, now(e)); bar(e); } break;
    case 'seeked': if (s.seeking) { s.seeking = false; later(e, 'timeupdate'); later(e, 'seeked'); faro.updateCues(e, now(e)); set(e, s.next); mark(e); bar(e); } break;
    case 'progress': if (performance.now() - s.told > 350) { s.told = performance.now(); later(e, 'progress'); bar(e); } break;
    case 'loaded': if (s.info && !Number.isFinite(s.info[2])) { s.info = faro.mediaInfo(e); later(e, 'durationchange'); } s.net = IDLE; later(e, 'progress'); later(e, 'suspend'); break;
    case 'ended':
      if (e.hasAttribute('loop') && !s.paused) { go(e, 0); break; }
      mark(e); s.ended = true; s.from = null;
      later(e, 'timeupdate');
      if (!s.paused) { s.paused = true; later(e, 'pause'); }
      sync(e); later(e, 'ended');
      break;
    case 'failed': fail(e, a, b);
  }
  cling(e);
};
faro.hook('media', (e, kind, a, b) => { if (!(kind === 'metadata' && of(e).source)) hear(e, kind, a, b); });
const go = (e, at) => {
  const s = of(e), end = s.info?.[2];
  if (s.ready === 0) { s.start = Math.max(0, at); return; }
  at = Math.min(Math.max(0, at), end > 0 ? end : at);
  mark(e); s.from = null;
  s.seeking = true; s.ended = false; s.ready = 1; s.next = 1; faro.mediaSeek(e, at); sync(e);
  later(e, 'seeking');
};
faro.hook('mediaAdded', (e) => { const s = of(e); faro.syncTracks(e); if (s.net === EMPTY && (e.hasAttribute('src') || e.querySelector(':scope > source'))) select(e); else if (s.ready === 4 && s.autoplaying && s.paused && e.autoplay && mayPlay(e)) e.play().catch(() => {}); bar(e); });
faro.hook('mediaSource', (e) => { if (e.hasAttribute('src')) { of(e).object = null; load(e); } });
faro.hook('mediaRemoved', (e) => queueMicrotask(() => { if (!e.isConnected) e.pause(); }));

// ---------------------------------------------------------------------- lo que usa la página

const range = (v, what, lo, hi) => { v = Number(v); if (!Number.isFinite(v)) throw new TypeError(`Failed to set the '${what}' property on 'HTMLMediaElement': The provided double value is non-finite.`); if (v < lo || v > hi) return null; return v; };
faro.mixin(HTMLMediaElement.prototype, {
  get networkState() { return of(this).net; }, get readyState() { return of(this).ready; }, get error() { return of(this).error; }, get currentSrc() { return of(this).src; },
  get paused() { return of(this).paused; }, get ended() { const s = of(this), end = s.info?.[2]; return s.ended || (s.ready >= 2 && !s.seeking && !this.loop && end > 0 && now(this) >= end); }, get seeking() { return of(this).seeking; },
  get duration() { return of(this).info?.[2] ?? NaN; },
  get currentTime() { return now(this); },
  set currentTime(v) { v = Number(v); if (!Number.isFinite(v)) throw new TypeError("Failed to set the 'currentTime' property on 'HTMLMediaElement': The provided double value is non-finite."); go(this, v); },
  fastSeek(t) { this.currentTime = t; },
  get volume() { return of(this).volume; },
  set volume(v) {
    const n = range(v, 'volume', 0, 1), s = of(this);
    if (n === null) faro.fail('IndexSizeError', `Failed to set the 'volume' property on 'HTMLMediaElement': The volume provided (${v}) is outside the range [0, 1].`);
    if (n !== s.volume) { s.volume = n; sync(this); later(this, 'volumechange'); }
  },
  get muted() { return of(this).muted; }, set muted(v) { const s = of(this); if (s.muted !== !!v) { s.muted = !!v; sync(this); later(this, 'volumechange'); } },
  get playbackRate() { return of(this).rate; },
  set playbackRate(v) {
    const n = range(v, 'playbackRate', -Infinity, Infinity), s = of(this);
    if (n < 0 || (n > 0 && n < 0.0625) || n > 16) faro.fail('NotSupportedError', `Failed to set the 'playbackRate' property on 'HTMLMediaElement': The provided playback rate (${n}) is not in the supported playback range.`);
    if (n !== s.rate) { s.rate = n; sync(this); later(this, 'ratechange'); }
  },
  get defaultPlaybackRate() { return of(this).defaultRate; }, set defaultPlaybackRate(v) { const s = of(this), n = Number(v); if (n !== s.defaultRate) { s.defaultRate = n; later(this, 'ratechange'); } },
  get buffered() { const s = of(this); return new TimeRanges((s.isOpen && s.ready > 0 && faro.mediaRanges(this)) || []); },
  get seekable() { const s = of(this), end = s.info?.[2]; return new TimeRanges(s.ready === 0 ? [] : Number.isFinite(end) ? [0, end] : faro.mediaRanges(this) ?? []); },
  get played() { mark(this); return new TimeRanges(joined(of(this).played)); },
  get srcObject() { return of(this).object; },
  set srcObject(v) {
    if (v !== null && !(v instanceof G.MediaSource)) throw new TypeError("Failed to set the 'srcObject' property on 'HTMLMediaElement': Failed to convert value to 'MediaStream'.");
    const s = of(this); close(this); s.object = v; load(this);
  },
  get preservesPitch() { return of(this).pitch ?? true; }, set preservesPitch(v) { of(this).pitch = !!v; }, get disableRemotePlayback() { return this.hasAttribute('disableremoteplayback'); }, set disableRemotePlayback(v) { this.toggleAttribute('disableremoteplayback', !!v); },
  get mediaKeys() { return null; }, get sinkId() { return ''; },
  setMediaKeys() { return Promise.reject(new DOMException('Unsupported', 'NotSupportedError')); }, setSinkId() { return Promise.resolve(); },
  load() { load(this); },
  canPlayType(type) {
    if (!arguments.length) throw new TypeError("Failed to execute 'canPlayType' on 'HTMLMediaElement': 1 argument required, but only 0 present.");
    return faro.canPlay(String(type));
  },
  play() {
    const s = of(this);
    if (s.error?.code === 4) return Promise.reject(new DOMException('Failed to load because no supported source was found.', 'NotSupportedError'));
    if (!mayPlay(this)) return Promise.reject(new DOMException("play() failed because the user didn't interact with the document first. https://goo.gl/xX8pDD", 'NotAllowedError'));
    if (s.net === EMPTY) select(this);
    s.isPending?.();
    if (s.ended) go(this, 0);
    const done = new Promise((yes, no) => s.waiting.push([yes, no]));
    if (s.paused) { s.paused = false; sync(this); later(this, 'play'); if (s.ready >= 3) { later(this, 'playing'); soon(this); } else later(this, 'waiting'); } else if (s.ready >= 3) soon(this);
    s.autoplaying = false; mark(this);
    // La promesa se rechaza también si la página no la mira, y no por eso hay que quejarse en la consola.
    return done;
  },
  pause() {
    const s = of(this);
    if (s.net === EMPTY && (this.hasAttribute('src') || this.querySelector(':scope > source'))) select(this);
    s.autoplaying = false;
    if (s.paused) return;
    mark(this); s.paused = true; s.from = null; sync(this);
    const all = s.waiting; s.waiting = [];
    faro.queueTask(() => { faro.fire(this, 'timeupdate'); faro.fire(this, 'pause'); });
    for (const [, no] of all) no(new DOMException('The play() request was interrupted by a call to pause(). https://goo.gl/LdLk22', 'AbortError'));
  },
});
for (const [name, value] of Object.entries({ NETWORK_EMPTY: 0, NETWORK_IDLE: 1, NETWORK_LOADING: 2, NETWORK_NO_SOURCE: 3, HAVE_NOTHING: 0, HAVE_METADATA: 1, HAVE_CURRENT_DATA: 2, HAVE_FUTURE_DATA: 3, HAVE_ENOUGH_DATA: 4 })) {
  for (const o of [HTMLMediaElement, HTMLMediaElement.prototype]) Object.defineProperty(o, name, { value, enumerable: true });
}
/** Las llamadas a `requestVideoFrameCallback`, de una en una por imagen. */
let last = 0; const frames = new WeakMap();
// Los botones propios de Faro no bajan el vídeo ni cambian su velocidad, así que lo que se quite con esto ya está quitado.
const lists = new WeakMap();
faro.properties(HTMLMediaElement.prototype, {
  controlsList: {
    get() { return lists.get(this) ?? lists.set(this, faro.tokens(this, 'controlslist', 'nodownload nofullscreen noremoteplayback noplaybackrate')).get(this); },
    set(v) { this.setAttribute('controlslist', v); },
  },
});
faro.mixin(HTMLVideoElement.prototype, {
  get webkitDecodedFrameCount() { return faro.mediaFrames(this)?.[0] ?? 0; }, get webkitDroppedFrameCount() { return faro.mediaFrames(this)?.[1] ?? 0; },
  get videoWidth() { const s = of(this); return s.ready > 0 ? s.info[0] : 0; }, get videoHeight() { const s = of(this); return s.ready > 0 ? s.info[1] : 0; },
  getVideoPlaybackQuality() { const [totalVideoFrames, droppedVideoFrames] = faro.mediaFrames(this) ?? [0, 0]; return { creationTime: performance.now(), totalVideoFrames, droppedVideoFrames, corruptedVideoFrames: 0 }; },
  requestVideoFrameCallback(f) {
    const id = ++last, all = frames.get(this) ?? frames.set(this, new Map()).get(this), seen = faro.mediaFrames(this)?.[0] ?? 0;
    const wait = (time) => {
      if (!all.has(id)) return;
      const count = faro.mediaFrames(this)?.[0] ?? 0;
      if (count === seen) { requestAnimationFrame(wait); return; }
      all.delete(id); f(time, { presentationTime: time, expectedDisplayTime: time, width: this.videoWidth, height: this.videoHeight, mediaTime: this.currentTime, presentedFrames: count });
    };
    all.set(id, f); requestAnimationFrame(wait); return id;
  },
  cancelVideoFrameCallback(id) { frames.get(this)?.delete(id); },
  requestPictureInPicture() { return Promise.reject(new DOMException('Picture-in-Picture is not available.', 'NotSupportedError')); },
  get disablePictureInPicture() { return this.hasAttribute('disablepictureinpicture'); }, set disablePictureInPicture(v) { this.toggleAttribute('disablepictureinpicture', !!v); },
});

/** Lo que contesta `canPlayType` a un tipo con sus códecs. */
const KINDS = { 'video/mp4': 'maybe', 'audio/mp4': 'maybe', 'video/x-m4v': 'maybe', 'audio/x-m4a': 'maybe', 'video/webm': 'maybe', 'audio/webm': 'maybe' };
const WEBM = /^(vp9|vp09|av01|opus|vorbis)/i;
faro.canPlay = (type) => {
  const [kind, ...rest] = type.split(';'), name = kind.trim().toLowerCase();
  if (!KINDS[name]) return '';
  const codecs = /codecs\s*=\s*(?:"([^"]*)"|'([^']*)'|([^;\s]*))/i.exec(rest.join(';'));
  const list = codecs ? (codecs[1] ?? codecs[2] ?? codecs[3]).split(',').map((c) => c.trim()).filter(Boolean) : [];
  if (!list.length) return KINDS[name];
  return list.every((c) => faro.canDecode(c) && (!name.endsWith('webm') || WEBM.test(c))) ? 'probably' : '';
};

/** `navigator.mediaCapabilities`: dice que sí solo a lo que sabe abrir `faro.canPlay`, y eso lo descodifica el chip, así que va fluido y gasta poco. */
const member = (o, name, from) => { const v = o[name]; if (v === undefined) throw new TypeError(`${from}: Required member is undefined.`); return v; };
/** Lo que pone en `video` o en `audio`, con sus errores. */
const partOf = (o, part, what) => {
  const c = o[part];
  if (c === undefined || c === null) return null;
  const C = part === 'video' ? 'VideoConfiguration' : 'AudioConfiguration', from = (name) => `${what}Failed to read the '${part}' property from 'MediaConfiguration': Failed to read the '${name}' property from '${C}'`;
  const number = (name) => { const n = Number(member(c, name, from(name))); if (!Number.isFinite(n)) throw new TypeError(`${from(name)}: The provided double value is non-finite.`); return n; };
  if (typeof c !== 'object') throw new TypeError(`${what}Failed to read the '${part}' property from 'MediaConfiguration': The provided value is not of type '${C}'.`);
  if (part === 'audio') return { type: String(member(c, 'contentType', from('contentType'))) };
  const bitrate = number('bitrate'), type = String(member(c, 'contentType', from('contentType'))), rate = number('framerate');
  number('height'); number('width');
  return { type, isWrong: !(rate > 0) || bitrate < 0 };
};
class MediaCapabilities {
  constructor(key) { if (key !== made) throw new TypeError("Failed to construct 'MediaCapabilities': Illegal constructor"); }
  #ask(name, type, kinds, given, o) {
    const what = `Failed to execute '${name}' on 'MediaCapabilities': `;
    if (!given) throw new TypeError(`${what}1 argument required, but only 0 present.`);
    if (typeof o !== 'object' || o === null) throw new TypeError(`${what}The provided value is not of type '${type}Configuration'.`);
    const audio = partOf(o, 'audio', what), video = partOf(o, 'video', what), kind = String(member(o, 'type', `${what}Failed to read the 'type' property from '${type}Configuration'`));
    if (!kinds.includes(kind)) throw new TypeError(`${what}${type === 'MediaDecoding' ? "Failed to read the 'type' property from 'MediaDecodingConfiguration': " : ''}The provided value '${kind}' is not a valid enum value of type ${type}Type.`);
    if (!audio && !video) throw new TypeError(`${what}The configuration dictionary has neither |video| nor |audio| specified and needs at least one of them.`);
    const isWrong = (c, part) => c && (c.isWrong || !new RegExp(`^(?:${part}|application)/[^;\\s]+\\s*(?:;|$)`, 'i').test(c.type));
    if (isWrong(video, 'video')) throw new TypeError(`${what}The video configuration dictionary is not valid.`);
    if (isWrong(audio, 'audio')) throw new TypeError(`${what}The audio configuration dictionary is not valid.`);
    // Hay que nombrar un códec y solo uno: si no, no se sabe por cuál se pregunta.
    const isKnown = (c, isVideo) => !c || (/codecs\s*=\s*["']?\s*(avc|hvc|hev|vp0?[89]|av01)/i.test(c.type) === isVideo && faro.canPlay(c.type) === 'probably' && !/codecs\s*=\s*("[^"]*|'[^']*),/i.test(c.type) && !/codecs\s*=\s*["']?vp9["']?\s*(;|$)/i.test(c.type));
    const supported = name === 'decodingInfo' && kind !== 'webrtc' && !o.keySystemConfiguration && isKnown(audio, false) && isKnown(video, true);
    return { powerEfficient: supported, smooth: supported, supported, ...(name === 'decodingInfo' ? { keySystemAccess: null } : {}) };
  }
  async decodingInfo(o) { return this.#ask('decodingInfo', 'MediaDecoding', ['file', 'media-source', 'webrtc'], arguments.length, o); }
  async encodingInfo(o) { return this.#ask('encodingInfo', 'MediaEncoding', ['webrtc'], arguments.length, o); }
}
const made = Symbol('hecho aquí');
/** Lo que una página dice que está sonando. Se guarda, pero todavía no se enseña en ningún sitio. */
class MediaMetadata {
  constructor(o) { faro.extend(this, 'MediaMetadata', [String(o?.title ?? ''), String(o?.artist ?? ''), String(o?.album ?? ''), Object.freeze([...(o?.artwork ?? [])])]); }
  static { faro.slots(this.prototype, 'MediaMetadata', 0, { title: String, artist: String, album: String, artwork: (list) => Object.freeze([...list]) }); }
}
class MediaSession {
  #state = 'none'; #metadata = null;
  get metadata() { return this.#metadata; }
  set metadata(v) { if (v !== null && faro.peek(v, 'MediaMetadata') === undefined) throw new TypeError("Failed to set the 'metadata' property on 'MediaSession': Failed to convert value to 'MediaMetadata'."); this.#metadata = v; }
  get playbackState() { return this.#state; } set playbackState(v) { if (['none', 'paused', 'playing'].includes(v)) this.#state = v; }
  setActionHandler() {} setPositionState() {} setMicrophoneActive() {} setCameraActive() {}
}
expose(MediaCapabilities, MediaMetadata, MediaSession);
/** Lo que de esto va en `navigator`, que se prepara después. */
faro.mediaMembers = () => {
  const capabilities = new MediaCapabilities(made), session = new MediaSession();
  faro.endow(G.navigator, 'Navigator', { mediaCapabilities: capabilities, mediaSession: session });
  if (faro.isWorker()) return;
  faro.mixin(G.Navigator.prototype, {
    // No hay ningún sistema anticopia.
    requestMediaKeySystemAccess() { return Promise.reject(new DOMException('Unsupported keySystem or supportedConfigurations.', 'NotSupportedError')); },
  });
  faro.mixin(Document.prototype, { get pictureInPictureEnabled() { return false; }, get pictureInPictureElement() { return null; }, exitPictureInPicture() { return Promise.reject(new DOMException('There is no Picture-in-Picture element in this document.', 'InvalidStateError')); } });
  faro.mixin(ShadowRoot.prototype, { get pictureInPictureElement() { return null; } });
};

// ---------------------------------------------------------------------- los controles

/** Pone al día la barra. En un vídeo en marcha se quita cuando el ratón lleva un rato quieto. */
const bar = (e) => {
  const s = of(e), isShown = e.hasAttribute('controls') && (e.localName === 'audio' || s.paused || s.isOver || s.grabbed);
  faro.mediaBar(e, isShown, s.paused, s.muted, s.volume, isShown ? faro.screenState(e) : null);
};
/** Ha entrado en la pantalla completa, o ha salido. */
faro.updateBar = (e) => { if (isBar(e)) bar(e); };
const HIDE = 3000;
const stir = (e) => {
  const s = of(e);
  s.isOver = true; clearTimeout(s.timer); bar(e);
  s.timer = setTimeout(() => { s.isOver = false; bar(e); }, HIDE);
};
let grab = null;
const toggle = (e) => { if (of(e).paused) e.play().catch(() => {}); else e.pause(); };
const slideTo = (e, part, along) => {
  if (part === 'timeline') { const end = of(e).info?.[2]; if (Number.isFinite(end)) go(e, along * end); }
  if (part === 'volume') { e.muted = false; e.volume = along; }
};
const isBar = (e) => e instanceof HTMLMediaElement && e.hasAttribute('controls');
/** Lo que hace la barra con el ratón, después de que la página haya podido evitarlo. Devuelve si era para ella. */
faro.mediaMouse = (kind, e, x, y) => {
  if (grab && kind === 'move') { slideTo(grab.e, grab.part, faro.mediaAlong(grab.e, grab.part, x)); return true; }
  if (grab && kind === 'up') { of(grab.e).grabbed = false; bar(grab.e); grab = null; return true; }
  if (!e || !isBar(e)) return false;
  if (kind === 'move') { stir(e); return false; }
  if (kind !== 'down') return false;
  const hit = faro.mediaHit(e, x, y);
  if (!hit) { if (e.localName === 'video') toggle(e); return true; }
  const [part, along] = hit;
  if (part === 'play') toggle(e);
  else if (part === 'mute') e.muted = !e.muted;
  else if (part === 'screen') faro.toggleScreen(e);
  else { grab = { e, part }; of(e).grabbed = true; slideTo(e, part, along); }
  return true;
};
/** Y con el teclado, si tiene el foco. */
faro.mediaKey = (e, key) => {
  if (!isBar(e)) return false;
  switch (key) {
    case ' ': toggle(e); break;
    case 'ArrowLeft': go(e, now(e) - 5); break; case 'ArrowRight': go(e, now(e) + 5); break;
    case 'ArrowUp': e.volume = Math.min(1, e.volume + 0.1); break; case 'ArrowDown': e.volume = Math.max(0, e.volume - 0.1); break;
    case 'm': case 'M': e.muted = !e.muted; break;
    default: return false;
  }
  stir(e); return true;
};
G.Audio = function Audio(src) { const e = document.createElement('audio'); e.preload = 'auto'; if (src !== undefined) e.src = src; return e; };
G.Audio.prototype = G.HTMLAudioElement.prototype;
