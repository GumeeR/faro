// Las pistas de texto de un vídeo: subtítulos, capítulos y datos. Se leen de archivos WebVTT o los mete la propia página.
const G = globalThis, { text, flag, link } = faro.reflect;
const KINDS = ['subtitles', 'captions', 'descriptions', 'chapters', 'metadata'];
/** Lo que solo se usa desde aquí de cada pista: el elemento que la trae y las líneas que tocan ahora. */
const inner = new WeakMap(), lists = new WeakMap(), owners = new WeakMap();

class TextTrackCue extends EventTarget {
  id = ''; pauseOnExit = false; track = null;
  constructor(start, end) { super(); this.startTime = Number(start); this.endTime = Number(end); }
}
class VTTCue extends TextTrackCue {
  region = null; vertical = ''; snapToLines = true; line = 'auto'; position = 'auto'; size = 100; align = 'center';
  constructor(start, end, text) { super(start, end); this.text = String(text); }
  getCueAsHTML() { const out = document.createDocumentFragment(); out.append(this.text.replaceAll(new RegExp('<[^>]*>', 'g'), '')); return out; }
}
class TextTrackCueList extends Array { getCueById(id) { return this.find((cue) => cue.id === id && id !== '') ?? null; } }
const listOf = (cues) => { const out = new TextTrackCueList(); for (const cue of cues) out.push(cue); return out; };
class TextTrack extends EventTarget {
  #cues = new TextTrackCueList(); #mode;
  constructor(kind, label, language, mode, id = '') { super(); Object.assign(this, { kind, label, language, id }); this.#mode = mode; inner.set(this, { element: null, active: [], media: null }); }
  get mode() { return this.#mode; }
  set mode(v) {
    if (!['disabled', 'hidden', 'showing'].includes(v) || v === this.#mode) return;
    this.#mode = v;
    const { element, media } = inner.get(this);
    if (v !== 'disabled' && element) fetchTrack(element);
    if (media) { const list = lists.get(media); if (v === 'disabled') inner.get(this).active = []; faro.queueTask(() => faro.fire(list, 'change')); faro.updateCues(media, media.currentTime); }
  }
  get cues() { return this.#mode === 'disabled' ? null : this.#cues; } get activeCues() { return this.#mode === 'disabled' ? null : listOf(inner.get(this).active); }
  addCue(cue) {
    cue.track?.removeCue(cue);
    const at = this.#cues.findIndex((c) => c.startTime > cue.startTime || (c.startTime === cue.startTime && c.endTime < cue.endTime));
    this.#cues.splice(at < 0 ? this.#cues.length : at, 0, cue); cue.track = this;
  }
  removeCue(cue) {
    const at = this.#cues.indexOf(cue);
    if (at < 0) faro.fail('NotFoundError', "Failed to execute 'removeCue' on 'TextTrack': The specified cue is not listed in the TextTrack's list of cues.");
    this.#cues.splice(at, 1); cue.track = null;
  }
}
class TextTrackList extends EventTarget {
  get length() { return this.all.length; } getTrackById(id) { return this.all.find((track) => track.id === id && id !== '') ?? null; } [Symbol.iterator]() { return this.all[Symbol.iterator](); }
  constructor() { super(); Object.defineProperty(this, 'all', { value: [] }); }
}
class TrackEvent extends Event { #track; constructor(type, o = {}) { super(type, o); this.#track = o.track ?? null; } get track() { return this.#track; } }
faro.handlers(TextTrackCue.prototype, ['enter', 'exit']); faro.handlers(TextTrack.prototype, ['cuechange']); faro.handlers(TextTrackList.prototype, ['change', 'addtrack', 'removetrack']);
faro.expose(TextTrackCue, VTTCue, TextTrackCueList, TextTrack, TextTrackList, TrackEvent);

const listFor = (e) => { if (!lists.has(e)) lists.set(e, new TextTrackList()); return lists.get(e); };
const add = (e, track) => { const list = listFor(e); inner.get(track).media = e; list[list.all.push(track) - 1] = track; faro.queueTask(() => faro.fire(list, 'addtrack', TrackEvent, { track })); };
/** Las pistas que traen los `<track>` de dentro. */
faro.syncTracks = (e) => {
  const list = listFor(e), here = [...e.children].filter((c) => c.localName === 'track');
  for (const c of here) if (!list.all.includes(c.track)) { add(e, c.track); if (c.default && c.track.mode === 'disabled') c.track.mode = 'showing'; }
  for (const track of [...list.all]) {
    const { element } = inner.get(track);
    if (!element || here.includes(element)) continue;
    const old = list.length; list.all.splice(list.all.indexOf(track), 1); inner.get(track).media = null;
    for (let i = 0; i < old; i++) if (i < list.length) list[i] = list.all[i]; else delete list[i];
    faro.queueTask(() => faro.fire(list, 'removetrack', TrackEvent, { track }));
  }
  return list;
};
/** Lo que se lee encima del vídeo ahora mismo. */
const caption = (e, list) => {
  const lines = list.all.filter((t) => t.mode === 'showing' && (t.kind === 'subtitles' || t.kind === 'captions')).flatMap((t) => inner.get(t).active).map((cue) => faro.plainCue(cue.text));
  faro.mediaCaption(e, lines.join('\n'));
};
const NAMED = { amp: '&', lt: '<', gt: '>', nbsp: '\u00a0', lrm: '\u200e', rlm: '\u200f' };
faro.plainCue = (text) => String(text ?? '').replaceAll(/<[^>]*>/g, '').replaceAll(/&(\w+);/g, (all, name) => NAMED[name] ?? all);
/** Qué líneas tocan ahora, y a quién hay que avisar de que han cambiado. */
faro.updateCues = (e, now) => {
  const list = lists.get(e);
  if (!list?.length) return;
  for (const track of list.all) {
    if (track.mode === 'disabled') continue;
    const own = inner.get(track), active = track.cues.filter((cue) => cue.startTime <= now && now < cue.endTime), old = own.active;
    if (active.length === old.length && active.every((cue, i) => cue === old[i])) continue;
    own.active = active;
    for (const cue of old) if (!active.includes(cue)) { faro.fire(cue, 'exit'); if (cue.pauseOnExit) e.pause(); }
    for (const cue of active) if (!old.includes(cue)) faro.fire(cue, 'enter');
    faro.fire(track, 'cuechange'); if (own.element) faro.fire(own.element, 'cuechange');
  }
  caption(e, list);
};

// ---------------------------------------------------------------------- WebVTT

const TIME = /^(?:(\d{2,}):)?([0-5]\d):([0-5]\d)\.(\d{3})$/;
const seconds = (t) => { const m = TIME.exec(t); return m ? (m[1] ?? 0) * 3600 + m[2] * 60 + +m[3] + m[4] / 1000 : NaN; };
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
    const [from, rest] = lines[at].split('-->').map((s) => s.trim()), [to, ...how] = rest.split(/\s+/), start = seconds(from), end = seconds(to);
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
    if (!s.track) { s.track = new TextTrack(this.kind, this.label, this.srclang, 'disabled', this.id); inner.get(s.track).element = this; } else Object.assign(s.track, { kind: this.kind, label: this.label, language: this.srclang, id: this.id });
    return s.track;
  },
});
faro.constants(G.HTMLTrackElement, { NONE, LOADING, LOADED, ERROR });
faro.mixin(HTMLMediaElement.prototype, {
  get textTracks() { return faro.syncTracks(this); },
  addTextTrack(kind, label = '', language = '') {
    if (!KINDS.includes(kind)) throw new TypeError(`Failed to execute 'addTextTrack' on 'HTMLMediaElement': The provided value '${kind}' is not a valid enum value of type TextTrackKind.`);
    const track = new TextTrack(kind, String(label), String(language), 'hidden');
    add(this, track); return track;
  },
});
