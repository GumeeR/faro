// Las pistas de texto de un vídeo: subtítulos, capítulos y datos. Se leen de archivos WebVTT o los mete la propia página.
const G = globalThis, { text, flag, link } = faro.reflect;
const KINDS = ['subtitles', 'captions', 'descriptions', 'chapters', 'metadata'];
/** Lo que solo se usa desde aquí de cada pista: el elemento que la trae, sus líneas, las que tocan ahora y el vídeo. */
const inner = new WeakMap(), lists = new WeakMap(), owners = new WeakMap();

const seconds = (v) => { const n = Number(v); if (Number.isNaN(n)) throw new TypeError("Failed to set a time of 'TextTrackCue': The provided double value is non-finite."); return n; };
const among = (names) => (v) => { v = String(v); return names.includes(v) ? v : undefined; };
class TextTrackCue extends EventTarget {
  constructor(key, start, end) { if (key !== inner) throw new TypeError("Failed to construct 'TextTrackCue': Illegal constructor"); super(); faro.extend(this, 'TextTrackCue', [null, '', seconds(start), seconds(end), false]); }
  static { faro.fields(this.prototype, 'TextTrackCue', ['track']); faro.slots(this.prototype, 'TextTrackCue', 1, { id: String, startTime: seconds, endTime: seconds, pauseOnExit: Boolean }); }
}
const PERCENT = (v) => { const n = Number(v); if (!(n >= 0 && n <= 100)) faro.fail('IndexSizeError', `The value provided (${v}) is outside the range [0, 100].`); return n; };
class VTTCue extends TextTrackCue {
  constructor(start, end, text) { super(inner, start, end); faro.extend(this, 'VTTCue TextTrackCue', ['', true, 'auto', 'auto', 100, 'center', String(text), null]); }
  static {
    faro.slots(this.prototype, 'VTTCue', 5, { vertical: among(['', 'rl', 'lr']), snapToLines: Boolean, line: (v) => (v === 'auto' ? v : Number(v)), position: (v) => (v === 'auto' ? v : PERCENT(v)), size: PERCENT, align: among(['start', 'center', 'end', 'left', 'right']), text: String, region: (v) => v ?? null });
  }
  getCueAsHTML() { const out = document.createDocumentFragment(); out.append(this.text.replaceAll(new RegExp('<[^>]*>', 'g'), '')); return out; }
}
const listCues = faro.listing('TextTrackCueList', { getCueById(id) { id = String(id); for (let i = 0; id && i < this.length; i++) if (this[i].id === id) return this[i]; return null; } }, false);
const TRACK = 'TextTrack', TextTrack = faro.closed(TRACK, EventTarget, {
  get mode() { return faro.need(this, TRACK, 4); },
  set mode(v) {
    if (!['disabled', 'hidden', 'showing'].includes(v) || v === faro.need(this, TRACK, 4)) return;
    faro.change(this, TRACK, 4, v);
    const own = inner.get(this), { element, media } = own;
    if (v !== 'disabled' && element) fetchTrack(element);
    if (media) { const list = lists.get(media); if (v === 'disabled') setActive(own, []); faro.queueTask(() => faro.fire(list, 'change')); faro.updateCues(media, media.currentTime); }
  },
  get cues() { return faro.need(this, TRACK, 4) === 'disabled' ? null : inner.get(this).list; }, get activeCues() { return faro.need(this, TRACK, 4) === 'disabled' ? null : inner.get(this).activeList; },
  addCue(cue) {
    const { cues } = trackOf(this);
    cue.track?.removeCue(cue);
    const at = cues.findIndex((c) => c.startTime > cue.startTime || (c.startTime === cue.startTime && c.endTime < cue.endTime));
    cues.splice(at < 0 ? cues.length : at, 0, cue); faro.change(cue, 'TextTrackCue', 0, this);
  },
  removeCue(cue) {
    const { cues } = trackOf(this), at = cues.indexOf(cue);
    if (at < 0) faro.fail('NotFoundError', "Failed to execute 'removeCue' on 'TextTrack': The specified cue is not listed in the TextTrack's list of cues.");
    cues.splice(at, 1); faro.change(cue, 'TextTrackCue', 0, null);
  },
});
faro.fields(TextTrack.prototype, TRACK, ['kind', 'label', 'language', 'id']);
const trackOf = (track) => { faro.need(track, TRACK); return inner.get(track); }, setActive = (own, cues) => { own.active.splice(0, own.active.length, ...cues); };
const newTrack = (kind, label, language, mode, id = '') => {
  const track = faro.target(TextTrack.prototype, TRACK, kind, label, language, id, mode), cues = [], active = [];
  inner.set(track, { element: null, media: null, cues, list: listCues(cues), active, activeList: listCues(active) });
  return track;
};
const all = (list) => faro.need(list, 'TextTrackList'), TextTrackList = faro.closed('TextTrackList', EventTarget, {
  get length() { return all(this).length; }, getTrackById(id) { return all(this).find((track) => track.id === String(id) && id !== '') ?? null; },
});
Object.defineProperty(TextTrackList.prototype, Symbol.iterator, { value: Array.prototype.values, writable: true, configurable: true });
class TrackEvent extends Event { #track; constructor(type, o = {}) { super(type, o); this.#track = o.track ?? null; } get track() { return this.#track; } }
faro.handlers(TextTrackCue.prototype, ['enter', 'exit']); faro.handlers(TextTrack.prototype, ['cuechange']); faro.handlers(TextTrackList.prototype, ['change', 'addtrack', 'removetrack']);
faro.expose(TextTrackCue, VTTCue, TrackEvent);

const listFor = (e) => { if (!lists.has(e)) lists.set(e, faro.target(TextTrackList.prototype, 'TextTrackList', [])); return lists.get(e); };
const add = (e, track) => { const list = listFor(e); inner.get(track).media = e; list[all(list).push(track) - 1] = track; faro.queueTask(() => faro.fire(list, 'addtrack', TrackEvent, { track })); };
/** Las pistas que traen los `<track>` de dentro. */
faro.syncTracks = (e) => {
  const list = listFor(e), tracks = all(list), here = [...e.children].filter((c) => c.localName === 'track');
  for (const c of here) if (!tracks.includes(c.track)) { add(e, c.track); if (c.default && c.track.mode === 'disabled') c.track.mode = 'showing'; }
  for (const track of [...tracks]) {
    const { element } = inner.get(track);
    if (!element || here.includes(element)) continue;
    const old = list.length; tracks.splice(tracks.indexOf(track), 1); inner.get(track).media = null;
    for (let i = 0; i < old; i++) if (i < tracks.length) list[i] = tracks[i]; else delete list[i];
    faro.queueTask(() => faro.fire(list, 'removetrack', TrackEvent, { track }));
  }
  return list;
};
/** Lo que se lee encima del vídeo ahora mismo. */
const caption = (e, list) => {
  const lines = all(list).filter((t) => t.mode === 'showing' && (t.kind === 'subtitles' || t.kind === 'captions')).flatMap((t) => inner.get(t).active).map((cue) => faro.plainCue(cue.text));
  faro.mediaCaption(e, lines.join('\n'));
};
const NAMED = { amp: '&', lt: '<', gt: '>', nbsp: '\u00a0', lrm: '\u200e', rlm: '\u200f' };
faro.plainCue = (text) => String(text ?? '').replaceAll(/<[^>]*>/g, '').replaceAll(/&(\w+);/g, (all, name) => NAMED[name] ?? all);
/** Qué líneas tocan ahora, y a quién hay que avisar de que han cambiado. */
faro.updateCues = (e, now) => {
  const list = lists.get(e);
  if (!list?.length) return;
  for (const track of all(list)) {
    if (track.mode === 'disabled') continue;
    const own = inner.get(track), active = own.cues.filter((cue) => cue.startTime <= now && now < cue.endTime), old = [...own.active];
    if (active.length === old.length && active.every((cue, i) => cue === old[i])) continue;
    setActive(own, active);
    for (const cue of old) if (!active.includes(cue)) { faro.fire(cue, 'exit'); if (cue.pauseOnExit) e.pause(); }
    for (const cue of active) if (!old.includes(cue)) faro.fire(cue, 'enter');
    faro.fire(track, 'cuechange'); if (own.element) faro.fire(own.element, 'cuechange');
  }
  caption(e, list);
};

// ---------------------------------------------------------------------- WebVTT

const TIME = /^(?:(\d{2,}):)?([0-5]\d):([0-5]\d)\.(\d{3})$/;
const timeOf = (t) => { const m = TIME.exec(t); return m ? (m[1] ?? 0) * 3600 + m[2] * 60 + +m[3] + m[4] / 1000 : NaN; };
const percent = (v) => { const n = v.endsWith('%') ? Number(v.slice(0, -1)) : NaN; return n >= 0 && n <= 100 ? n : null; };
const settings = (cue, text) => {
  for (const part of text.split(/\s+/)) {
    const at = part.indexOf(':'), [name, value] = [part.slice(0, at), part.slice(at + 1)], [first] = value.split(',');
    if (at < 1 || !value) continue;
    if (name === 'vertical' && ['rl', 'lr'].includes(value)) cue.vertical = value;
    if (name === 'align' && ['start', 'center', 'end', 'left', 'right'].includes(value)) cue.align = value;
    if (name === 'size' && percent(value) !== null) cue.size = percent(value);
    if (name === 'position' && percent(first) !== null) cue.position = percent(first);
    if (name === 'line') { const n = percent(first) ?? (/^-?\d+$/.test(first) ? Number(first) : null); if (n !== null) { cue.line = n; cue.snapToLines = !first.endsWith('%'); } }
  }
};
/** Las líneas de un archivo, o `null` si no lo es. */
faro.parseVtt = (text) => {
  const blocks = text.replace(/^\ufeff/, '').replaceAll(/\r\n?/g, '\n').split(/\n{2,}/), out = [];
  if (!/^WEBVTT(?:[ \t\n]|$)/.test(blocks[0])) return null;
  for (const block of blocks) {
    const lines = block.split('\n').filter((l, i, all) => l !== '' || i > 0 && i < all.length - 1), at = lines.findIndex((l) => l.includes('-->'));
    if (at < 0 || at > 1) continue;
    const [from, rest] = lines[at].split('-->').map((s) => s.trim()), [to, ...how] = rest.split(/\s+/), start = timeOf(from), end = timeOf(to);
    if (Number.isNaN(start) || Number.isNaN(end)) continue;
    const cue = new VTTCue(start, end, lines.slice(at + 1).join('\n'));
    if (at === 1) cue.id = lines[0];
    settings(cue, how.join(' ')); out.push(cue);
  }
  return out;
};
const NONE = 0, LOADING = 1, LOADED = 2, ERROR = 3;
const stateOf = (e) => { if (!owners.has(e)) owners.set(e, { ready: NONE, track: null, turn: 0 }); return owners.get(e); };
const fetchTrack = (e) => {
  const s = stateOf(e), src = e.getAttribute('src');
  if (s.ready !== NONE || src === null) return;
  s.ready = LOADING; const turn = ++s.turn;
  const end = (ready, name) => { if (s.turn === turn) { s.ready = ready; faro.fire(e, name); } };
  // Sin `crossorigin` solo valen los del mismo sitio.
  const mode = e.parentElement?.crossOrigin;
  faro.queueTask(() => G.fetch(e.src, { mode: mode ? 'cors' : 'same-origin', credentials: mode === 'use-credentials' ? 'include' : 'same-origin' }).then((r) => { if (!r.ok) throw r; return r.text(); }).then((body) => {
    const cues = faro.parseVtt(body);
    if (!cues || s.turn !== turn) { end(ERROR, 'error'); return; }
    for (const cue of cues) e.track.addCue(cue);
    end(LOADED, 'load'); if (e.parentElement?.localName !== undefined && lists.has(e.parentElement)) faro.updateCues(e.parentElement, e.parentElement.currentTime);
  }).catch(() => end(ERROR, 'error')));
};
faro.html('HTMLTrackElement', {
  kind: { get() { const v = this.getAttribute('kind')?.toLowerCase(); return v === undefined ? 'subtitles' : KINDS.includes(v) ? v : 'metadata'; }, set(v) { this.setAttribute('kind', v); } },
  src: link('src'), srclang: text('srclang'), label: text('label'), default: flag('default'),
}, HTMLElement, {
  get readyState() { return stateOf(this).ready; },
  get track() {
    const s = stateOf(this);
    if (!s.track) { s.track = newTrack(this.kind, this.label, this.srclang, 'disabled', this.id); inner.get(s.track).element = this; } else [this.kind, this.label, this.srclang, this.id].forEach((v, i) => faro.change(s.track, TRACK, i, v));
    return s.track;
  },
});
faro.constants(G.HTMLTrackElement, { NONE, LOADING, LOADED, ERROR });
faro.mixin(HTMLMediaElement.prototype, {
  get textTracks() { return faro.syncTracks(this); },
  addTextTrack(kind, label = '', language = '') {
    if (!KINDS.includes(kind)) throw new TypeError(`Failed to execute 'addTextTrack' on 'HTMLMediaElement': The provided value '${kind}' is not a valid enum value of type TextTrackKind.`);
    const track = newTrack(kind, String(label), String(language), 'hidden');
    add(this, track); return track;
  },
});
