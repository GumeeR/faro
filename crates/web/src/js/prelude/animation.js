// Las animaciones de los guiones: `Element.animate`, `Animation`, `KeyframeEffect` y `document.timeline`. Quien lleva la cuenta es el motor, que está en
// Rust; estos objetos son su mando. Una animación que viene de las hojas de estilos no tiene objeto hasta que alguien pregunta por ella.
const G = globalThis, { expose, fire } = faro;
const made = Symbol('animación'), nothing = () => {};

// ---------------------------------------------------------------------- reloj

class AnimationTimeline {
  constructor(key) { if (key !== made && new.target === AnimationTimeline) throw new TypeError('Illegal constructor'); }
  get currentTime() { return faro.motionNow() - (origins.get(this) ?? 0); } get duration() { return null; }
}
const origins = new WeakMap();
class DocumentTimeline extends AnimationTimeline { constructor(o) { super(made); origins.set(this, +(o?.originTime ?? 0) || 0); } }
const timeline = new DocumentTimeline();

// ---------------------------------------------------------------------- tiempos

const FILLS = ['none', 'forwards', 'backwards', 'both', 'auto'], DIRECTIONS = ['normal', 'reverse', 'alternate', 'alternate-reverse'], COMPOSITES = ['replace', 'add', 'accumulate'];
const START = { delay: 0, direction: 'normal', duration: 'auto', easing: 'linear', endDelay: 0, fill: 'auto', iterationStart: 0, iterations: 1 };
/** Lee unos tiempos sobre los que hubiera. `fail` lanza el error con el principio que le toque. */
const readTiming = (given, base, fail) => {
  const out = { ...base }, o = typeof given === 'number' || typeof given === 'string' ? { duration: given } : given ?? {};
  const finite = (name) => { if (o[name] !== undefined) { const v = +o[name]; if (!Number.isFinite(v)) fail(`Failed to read the '${name}' property from 'EffectTiming': The provided double value is non-finite.`); out[name] = v; } };
  finite('delay'); finite('endDelay'); finite('iterationStart');
  if (o.iterations !== undefined) { out.iterations = +o.iterations; if (!(out.iterations >= 0)) fail('iterationCount must be non-negative'); }
  if (out.iterationStart < 0) fail('iterationStart must be non-negative');
  if (o.duration !== undefined) { const v = o.duration; out.duration = v === 'auto' ? v : typeof v === 'string' ? NaN : +v; if (v !== 'auto' && !(out.duration >= 0)) fail('duration must be non-negative or auto'); }
  const word = (name, type, list) => { if (o[name] !== undefined) { out[name] = String(o[name]); if (!list.includes(out[name])) fail(`Failed to read the '${name}' property from 'EffectTiming': The provided value '${out[name]}' is not a valid enum value of type ${type}.`); } };
  word('fill', 'FillMode', FILLS); word('direction', 'PlaybackDirection', DIRECTIONS);
  if (o.easing !== undefined) out.easing = readEasing(o.easing, fail);
  return out;
};
const readEasing = (v, fail) => faro.easingText(String(v)) ?? fail(`'${v}' is not a valid value for easing`);
const packed = (t) => [t.delay, t.endDelay, t.iterationStart, t.iterations, t.duration === 'auto' ? 0 : t.duration, t.direction, t.fill === 'auto' ? 'none' : t.fill, t.easing];
const unpacked = ([delay, endDelay, iterationStart, iterations, duration, direction, fill, easing]) => ({ delay, direction, duration, easing, endDelay, fill, iterationStart, iterations });

// ---------------------------------------------------------------------- fotogramas

const RESERVED = ['offset', 'easing', 'composite', 'computedOffset'];
const hyphened = (name) => { let out = ''; for (const c of name) out += c >= 'A' && c <= 'Z' ? '-' + c.toLowerCase() : c; return out; };
const camel = (name) => { if (name.startsWith('--')) return name; if (name === 'float') return 'cssFloat'; if (name === 'offset') return 'cssOffset'; let out = ''; for (let i = 0; i < name.length; i++) out += name[i] === '-' && i + 1 < name.length ? name[++i].toUpperCase() : name[i]; return out; };
/** El valor de una propiedad, como `[nombre en el objeto, nombre en CSS, texto]`, o nada si no la hay. */
const property = (key, value) => {
  if (RESERVED.includes(key) || key === 'float') return null;
  const found = faro.keyframeValue(key.includes('-') && !key.startsWith('--') ? '' : key, value);
  return found && (found[1] !== null ? [key, ...found] : [key, found[0], null]);
};
const readOffset = (v, fail) => { if (v === null || v === undefined) return null; v = +v; if (!Number.isFinite(v)) fail('The provided double value is non-finite.'); return v; };
const readComposite = (v, fail) => (v === undefined || v === 'auto' ? 'auto' : COMPOSITES.includes(String(v)) ? String(v) : fail(`The provided value '${v}' is not a valid enum value of type CompositeOperationOrAuto.`));
/** Fotogramas: una lista de ellos, o un objeto con una lista de valores por propiedad (Web Animations 1 §6.6.3). */
const readFrames = (given, fail) => {
  if (given === null || given === undefined) return [];
  if (typeof given !== 'object' && typeof given !== 'function') fail("parameter 1 is not of type 'object'.");
  const frames = [];
  if (typeof given[Symbol.iterator] === 'function') {
    for (const item of given) {
      if (item !== null && item !== undefined && typeof item !== 'object') fail('Keyframes must be objects.');
      const o = item ?? {}, frame = { offset: readOffset(o.offset, fail), easing: String(o.easing ?? 'linear'), composite: readComposite(o.composite, fail), values: [] };
      for (const key of Object.keys(o)) { const v = property(key, o[key]); if (v) frame.values.push(v); }
      frames.push(frame);
    }
  } else {
    const at = new Map();
    for (const key of Object.keys(given)) {
      if (RESERVED.includes(key)) continue;
      const values = Array.isArray(given[key]) || (typeof given[key] === 'object' && given[key]?.[Symbol.iterator]) ? [...given[key]] : [given[key]];
      values.forEach((value, i) => {
        const v = property(key, value), offset = values.length === 1 ? 1 : i / (values.length - 1);
        if (!v) return;
        if (!at.has(offset)) at.set(offset, { offset: null, easing: 'linear', composite: 'auto', values: [], computed: offset });
        at.get(offset).values.push(v);
      });
    }
    frames.push(...[...at.values()].sort((a, b) => a.computed - b.computed));
    const all = (v) => (v === undefined ? [] : Array.isArray(v) ? v : [v]), offsets = all(given.offset), easings = all(given.easing), composites = all(given.composite);
    frames.forEach((frame, i) => {
      if (i < offsets.length) frame.offset = readOffset(offsets[i], fail);
      if (easings.length) frame.easing = String(easings[i % easings.length]);
      if (composites.length) frame.composite = readComposite(composites[i % composites.length], fail);
    });
  }
  let last = 0;
  for (const { offset } of frames) {
    if (offset === null) continue;
    if (offset < 0 || offset > 1) fail('Offsets must be null or in the range [0,1].');
    if (offset < last) fail('Offsets must be monotonically non-decreasing.');
    last = offset;
  }
  for (const frame of frames) frame.easing = readEasing(frame.easing, fail);
  spread(frames);
  return frames;
};
/** Reparte los que no dicen en qué momento van entre los que sí. */
const spread = (frames) => {
  const n = frames.length;
  frames.forEach((f, i) => { f.computed = f.offset ?? (i === n - 1 ? 1 : i === 0 ? 0 : null); });
  for (let i = 0; i < n; i++) {
    if (frames[i].computed !== null) continue;
    let j = i; while (frames[j].computed === null) j++;
    const from = frames[i - 1].computed, step = (frames[j].computed - from) / (j - i + 1);
    for (let k = i; k < j; k++) frames[k].computed = from + step * (k - i + 1);
    i = j;
  }
};
const packFrames = (frames) => frames.map((f) => [f.computed, f.easing, f.composite === 'auto' ? null : f.composite, f.values.filter((v) => v[2] !== null).map((v) => [v[1], v[2]])]);

// ---------------------------------------------------------------------- efectos

/** Lo de cada efecto: elemento, tiempos, fotogramas, modo y, si está puesto en alguna, su animación. */
const effects = new WeakMap();
const construct = (what) => (message) => { throw new TypeError(`Failed to construct '${what}': ${message}`); };
const execute = (what, on) => (message) => { throw new TypeError(`Failed to execute '${what}' on '${on}': ${message}`); };
class AnimationEffect {
  constructor(key) { if (key !== made) throw new TypeError('Illegal constructor'); }
  getTiming() { return { ...current(this).timing }; }
  getComputedTiming() {
    const e = current(this), t = e.timing, out = { ...t, duration: t.duration === 'auto' ? 0 : t.duration, fill: t.fill === 'auto' ? 'none' : t.fill };
    const [activeDuration, endTime] = faro.timingEnds(packed(t)), [progress, currentIteration] = e.animation ? faro.motionMoment(parts.get(e.animation).handle) : [null, null];
    return { ...out, activeDuration, currentIteration, endTime, localTime: e.animation?.currentTime ?? null, progress };
  }
  updateTiming(o) {
    const e = current(this);
    e.timing = readTiming(o, e.timing, execute('updateTiming', 'AnimationEffect'));
    e.isOwn = true;
    if (e.animation) { faro.motionTiming(parts.get(e.animation).handle, packed(e.timing)); settle(e.animation); }
  }
}
/** El efecto de una animación de las hojas de estilos dice lo que digan ellas mientras no lo cambie un guion. */
const current = (effect) => {
  const e = effects.get(effect);
  if (e.isStyled && e.animation) {
    const [, , , timing, frames, composite] = faro.motionAbout(parts.get(e.animation).handle);
    if (!e.isOwn) e.timing = unpacked(timing);
    if (!e.hasOwnFrames) { e.composite = composite; e.frames = frames.map(([offset, easing, mode, values]) => ({ offset, computed: offset, easing, composite: mode ?? 'auto', values: values.map(([name, text]) => [camel(name), name, text]) })); }
  }
  return e;
};
const readTarget = (target, fail) => (target === null || faro.isElement(target) ? target : fail("parameter 1 is not of type 'Element'."));
const readPseudo = (v) => { if (v === null || v === undefined) return null; v = String(v); if (!v.startsWith(':')) faro.fail('SyntaxError', `Failed to set the 'pseudoElement' property on 'KeyframeEffect': '${v}' is not a valid pseudo-element.`); return v.startsWith('::') ? v : ':' + v; };
class KeyframeEffect extends AnimationEffect {
  constructor(target, frames, o) {
    super(made);
    const fail = construct('KeyframeEffect');
    if (target === made) return;
    if (arguments.length < 1) fail('1 argument required, but only 0 present.');
    if (target instanceof KeyframeEffect) { const from = current(target); effects.set(this, { ...from, timing: { ...from.timing }, animation: null, isStyled: false }); return; }
    const isObject = typeof o === 'object' && o;
    effects.set(this, { target: readTarget(target, fail), pseudo: isObject ? readPseudo(o.pseudoElement) : null, frames: readFrames(frames, fail), timing: readTiming(o, START, fail), composite: isObject && o.composite !== undefined ? (COMPOSITES.includes(o.composite) ? o.composite : fail(`The provided value '${o.composite}' is not a valid enum value of type CompositeOperation.`)) : 'replace', animation: null });
  }
  get target() { return effects.get(this).target; } set target(v) { const e = effects.get(this); e.target = readTarget(v, (m) => { throw new TypeError(`Failed to set the 'target' property on 'KeyframeEffect': ${m}`); }); push(e, 'place'); }
  get pseudoElement() { return effects.get(this).pseudo; } set pseudoElement(v) { const e = effects.get(this); e.pseudo = readPseudo(v); push(e, 'place'); }
  get composite() { return current(this).composite; } set composite(v) { const e = current(this); if (COMPOSITES.includes(v)) { e.composite = v; e.hasOwnFrames = true; push(e, 'frames'); } }
  getKeyframes() {
    return current(this).frames.map((f) => {
      const out = { offset: f.offset, easing: f.easing, composite: f.composite }, order = (k) => (k.startsWith('--') ? '~' : '') + k;
      for (const [key, , value] of [...f.values].sort((a, b) => (order(a[0]) < order(b[0]) ? -1 : 1))) if (value !== null) out[key] = value;
      out.computedOffset = f.computed;
      return out;
    });
  }
  setKeyframes(frames) { const e = current(this); e.frames = readFrames(frames, execute('setKeyframes', 'KeyframeEffect')); e.hasOwnFrames = true; push(e, 'frames'); }
}
/** Le cuenta al motor lo que ha cambiado de un efecto, si está puesto en una animación. */
const push = (e, what) => {
  if (!e.animation) return;
  const { handle } = parts.get(e.animation);
  if (what !== 'frames') { faro.motionPlace(handle, e.target, e.pseudo); hold(e.animation); }
  if (what !== 'place') faro.motionFrames(handle, packFrames(e.frames), e.composite);
};

// ---------------------------------------------------------------------- animaciones

/** Lo de cada animación: su número y su asidero en el motor, su efecto y sus promesas. */
const parts = new WeakMap();
/** El objeto de cada animación. Puede tener quien la escuche aunque la página no la guarde: las que algún día acaban se conservan hasta entonces, y las
 * demás, mientras hagan algo y siga existiendo su elemento. */
const known = new Map(), busy = new Map(), owned = new WeakMap();
let limit = 64;
const remember = (id, a) => {
  if (known.size >= limit) { for (const [old, ref] of known) if (!ref.deref()) known.delete(old); limit = Math.max(64, known.size * 2); }
  known.set(id, new WeakRef(a));
};
const release = (id, p) => { busy.delete(id); if (p?.home) { owned.get(p.home).delete(id); p.home = null; } };
const hold = (a) => {
  const p = parts.get(a), { id } = p, target = p.effect ? effects.get(p.effect).target : null, s = state(a);
  release(id, p);
  if (target) { if (!owned.has(target)) owned.set(target, new Map()); owned.get(target).set(id, a); p.home = target; }
  if (s[3] === 'running' && s[2] !== 0 && Number.isFinite(faro.motionMoment(p.handle)[3])) busy.set(id, a);
};
const wrap = (id) => {
  const old = known.get(id)?.deref();
  if (old) return old;
  const found = faro.motionHold(id);
  if (!found) return null;
  const [kind, handle] = found, a = new kinds[kind](made, id, handle), [name, target, pseudo] = faro.motionAbout(handle), effect = new KeyframeEffect(made);
  Object.assign(parts.get(a), { name, effect });
  effects.set(effect, { target, pseudo, animation: a, isStyled: true, timing: START, frames: [], composite: 'replace' });
  hold(a);
  return a;
};
const state = (a) => faro.motionState(parts.get(a).handle);
const promise = (a, which) => {
  const p = parts.get(a), s = state(a), [turn, isKept] = which === 'ready' ? [s[5], s[6]] : [s[7], s[8]];
  let own = p[which];
  if (own && own.turn !== turn) { if (!own.isDone) { own.promise.catch(nothing); own.reject(new DOMException('The user aborted a request.', 'AbortError')); } own = null; }
  if (!own) { own = { turn, isDone: false }; own.promise = new Promise((ok, no) => { own.resolve = ok; own.reject = no; }); p[which] = own; }
  if (isKept && !own.isDone) { own.isDone = true; own.resolve(a); }
  return own.promise;
};
/** Pone al día las promesas que alguien haya pedido. */
const keep = (a) => { const p = parts.get(a); if (p.ready) promise(a, 'ready'); if (p.finished) promise(a, 'finished'); };
/** Lo que hay que hacer después de tocar una animación: si se queda acabada, se dice cuando termine el guion. */
const settle = (a) => {
  keep(a);
  const s = state(a);
  if (s[3] === 'finished' && !s[8]) faro.queueMicrotask(() => { if (faro.motionConclude(parts.get(a).handle)) keep(a); });
};
const act = (a, what, value, prefix) => {
  const p = parts.get(a);
  // Sin esto, una promesa que nadie ha pedido todavía y que se rompe ahora parecería que nunca existió.
  const wrong = faro.motionDo(p.handle, what, value);
  if (wrong) { const text = `${prefix}: ${wrong[1]}`; if (wrong[0] === 'TypeError') throw new TypeError(text); faro.fail(wrong[0], text); }
  hold(a);
  settle(a);
};
const number = (v, name) => { if (v === null || v === undefined) return null; v = +v; if (!Number.isFinite(v)) throw new TypeError(`Failed to set the '${name}' property on 'Animation': The provided double value is non-finite.`); return v; };
const doing = (what) => `Failed to execute '${what}' on 'Animation'`, setting = (what) => `Failed to set the '${what}' property on 'Animation'`;
class Animation extends EventTarget {
  #id = '';
  constructor(effect = null, clock = timeline, handle) {
    super();
    if (effect === made) { parts.set(this, { id: clock, handle, timeline }); remember(clock, this); return; }
    if (effect !== null && !(effect instanceof AnimationEffect)) throw new TypeError("Failed to construct 'Animation': parameter 1 is not of type 'AnimationEffect'.");
    if (clock !== null && !(clock instanceof AnimationTimeline)) throw new TypeError("Failed to construct 'Animation': parameter 2 is not of type 'AnimationTimeline'.");
    const [id, own] = faro.motionCreate();
    parts.set(this, { id, handle: own, timeline: clock, effect: null });
    remember(id, this);
    if (!clock) faro.motionDo(own, 'timeline', false);
    if (effect) attach(this, effect);
  }
  get id() { return this.#id; } set id(v) { this.#id = String(v); }
  get effect() { return parts.get(this).effect; } set effect(v) { if (v !== null && !(v instanceof AnimationEffect)) throw new TypeError("Failed to set the 'effect' property on 'Animation': Failed to convert value to 'AnimationEffect'."); attach(this, v); settle(this); }
  get timeline() { return parts.get(this).timeline; } set timeline(v) { parts.get(this).timeline = v; act(this, 'timeline', !!v, setting('timeline')); }
  get currentTime() { return state(this)[0]; } set currentTime(v) { act(this, 'time', number(v, 'currentTime'), setting('currentTime')); }
  get startTime() { return state(this)[1]; } set startTime(v) { act(this, 'start', number(v, 'startTime'), setting('startTime')); }
  get playbackRate() { return state(this)[2]; } set playbackRate(v) { act(this, 'rate', number(v, 'playbackRate') ?? 0, setting('playbackRate')); }
  get playState() { return state(this)[3]; } get pending() { return state(this)[4]; } get replaceState() { return state(this)[9] ? (parts.get(this).isPersisted ? 'persisted' : 'removed') : parts.get(this).isPersisted ? 'persisted' : 'active'; }
  get overallProgress() { const time = this.currentTime, end = parts.get(this).effect ? faro.motionMoment(parts.get(this).handle)[3] : 0; return time === null || !parts.get(this).effect ? null : end ? Math.min(1, Math.max(0, time / end)) : time < 0 ? 0 : 1; }
  get rangeStart() { return 'normal'; } get rangeEnd() { return 'normal'; }
  get ready() { return promise(this, 'ready'); } get finished() { return promise(this, 'finished'); }
  play() { act(this, 'play', null, doing('play')); } pause() { act(this, 'pause', null, doing('pause')); }
  finish() { act(this, 'finish', null, doing('finish')); } cancel() { act(this, 'cancel', null, doing('cancel')); }
  reverse() { act(this, 'reverse', null, doing('reverse')); } updatePlaybackRate(v) { act(this, 'change', +v, doing('updatePlaybackRate')); }
  persist() { parts.get(this).isPersisted = true; act(this, 'persist'); }
  commitStyles() {
    const { handle, effect } = parts.get(this), target = effect?.target;
    if (!target || effect.pseudoElement) faro.fail('NoModificationAllowedError', "Failed to execute 'commitStyles' on 'Animation': Animation not associated with a style element");
    if (!faro.isRendered(target)) faro.fail('InvalidStateError', "Failed to execute 'commitStyles' on 'Animation': Target element is not rendered.");
    const s = getComputedStyle(target), values = faro.motionNames(handle).map((name) => [name, s.getPropertyValue(name)]);
    for (const [name, value] of values) target.style.setProperty(name, value);
  }
}
const attach = (a, effect) => {
  const p = parts.get(a), old = p.effect && effects.get(p.effect);
  if (old) old.animation = null;
  p.effect = effect;
  if (!effect) { release(p.id, p); faro.motionPlace(p.handle, null, null); faro.motionFrames(p.handle, [], 'replace'); faro.motionTiming(p.handle, packed(START)); return; }
  const e = current(effect);
  if (e.animation && e.animation !== a) e.animation.effect = null;
  Object.assign(e, { animation: a, isStyled: false });
  faro.motionTiming(p.handle, packed(e.timing));
  push(e);
};
faro.handlers(Animation.prototype, ['finish', 'cancel', 'remove']);
class CSSAnimation extends Animation { constructor(key, id, handle) { if (key !== made) throw new TypeError('Illegal constructor'); super(key, id, handle); } get animationName() { return parts.get(this).name; } }
class CSSTransition extends Animation { constructor(key, id, handle) { if (key !== made) throw new TypeError('Illegal constructor'); super(key, id, handle); } get transitionProperty() { return parts.get(this).name; } }
const kinds = { Animation, CSSAnimation, CSSTransition };
class AnimationPlaybackEvent extends Event {
  #times;
  constructor(type, o) { super(type, o); this.#times = [o?.currentTime ?? null, o?.timelineTime ?? null]; }
  get currentTime() { return this.#times[0]; } get timelineTime() { return this.#times[1]; }
}
expose(AnimationTimeline, DocumentTimeline, AnimationEffect, KeyframeEffect, Animation, CSSAnimation, CSSTransition, AnimationPlaybackEvent);

const wrapAll = (ids) => ids.map(wrap).filter(Boolean);
const animatable = {
  animate(frames, o) {
    const fail = execute('animate', 'Element'), isObject = typeof o === 'object' && o;
    if (!arguments.length) fail('1 argument required, but only 0 present.');
    const effect = new KeyframeEffect(this);
    Object.assign(effects.get(effect), { frames: readFrames(frames, fail), timing: readTiming(o, START, fail), pseudo: isObject ? readPseudo(o.pseudoElement) : null, composite: isObject && o.composite !== undefined ? (COMPOSITES.includes(o.composite) ? o.composite : fail(`Failed to read the 'composite' property from 'KeyframeEffectOptions': The provided value '${o.composite}' is not a valid enum value of type CompositeOperation.`)) : 'replace' });
    const a = new Animation(effect, isObject && o.timeline !== undefined ? o.timeline : timeline);
    if (isObject && o.id !== undefined) a.id = o.id;
    a.play();
    return a;
  },
  getAnimations(o) { return wrapAll(faro.motionList(this, !!o?.subtree)); },
};
faro.mixin(Element.prototype, animatable);
faro.mixin(Document.prototype, { get timeline() { return timeline; }, getAnimations() { return this === document ? wrapAll(faro.motionList(null, true)) : []; } });
faro.mixin(ShadowRoot.prototype, { getAnimations() { return wrapAll(faro.motionList(this, true)); } });

// ---------------------------------------------------------------------- avisos del motor

faro.hook('motionStep', (ids) => { for (const id of ids) { const a = known.get(id)?.deref(); if (a) { keep(a); hold(a); } } });
faro.hook('motionIdle', (ids) => { for (const id of ids) { const a = known.get(id)?.deref(); release(id, a && parts.get(a)); } });
faro.hook('motionEvent', (type, target, name, elapsedTime, pseudoElement) => {
  if (typeof target === 'number') { const a = known.get(target)?.deref(); if (a) fire(a, type, AnimationPlaybackEvent, { currentTime: name, timelineTime: timeline.currentTime }); return; }
  const isTransition = type.startsWith('transition');
  fire(target, type, isTransition ? faro.Events.TransitionEvent : faro.Events.AnimationEvent, { [isTransition ? 'propertyName' : 'animationName']: name, elapsedTime, pseudoElement, bubbles: true, cancelable: true });
});
