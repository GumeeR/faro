// Las clases de sucesos y las propiedades `on…`.
const G = globalThis, { expose, constants } = faro;

/** Las clases de sucesos, para crear los del navegador aunque la página haya puesto otra cosa en su lugar. */
const Events = { __proto__: null, Event };
/** De cada clase: cuáles son sus datos, para la página y para quien pregunta, y cuántos lleva delante de los de sus hijas. */
const brands = new Map([[Event, { brand: '', count: 0 }]]), same = (v) => v;
const kinds = { number: Number, string: String, boolean: Boolean };
/** Crea una clase de suceso cuyos datos salen tal cual de lo que se le pasa al construirla. */
const event = (name, Base, defaults, convert = {}) => {
  const base = brands.get(Base), brand = base.brand ? `${name} ${base.brand}` : name, keys = Object.keys(defaults), count = keys.length;
  const others = keys.map((key) => defaults[key]), turns = keys.map((key, i) => convert[key] ?? kinds[typeof others[i]] ?? same);
  const c = { [name]: class extends Base {
    constructor(type, init) {
      if (!arguments.length) throw new TypeError(`Failed to construct '${name}': 1 argument required, but only 0 present.`);
      super(type, init);
      const own = [];
      for (let i = 0; i < count; i++) {
        const given = init?.[keys[i]];
        own[i] = given === undefined || (given === null && typeof others[i] === 'object') ? others[i] : turns[i](given);
      }
      faro.extend(this, brand, own);
    }
  } }[name];
  faro.fields(c.prototype, name, keys, base.count);
  brands.set(c, { brand, count: base.count + count });
  expose(c);
  return Events[name] = c;
};
faro.event = event;
faro.Events = Events;

const UIEvent = event('UIEvent', Event, { view: null, detail: 0 });
faro.mixin(UIEvent.prototype, { get which() { return 0; }, get sourceCapabilities() { return null; } });
const modifiers = { ctrlKey: false, shiftKey: false, altKey: false, metaKey: false };
const pressed = { getModifierState(key) { return !!{ Control: this.ctrlKey, Shift: this.shiftKey, Alt: this.altKey, Meta: this.metaKey }[key]; } };
const MouseEvent = event('MouseEvent', UIEvent, {
  screenX: 0, screenY: 0, clientX: 0, clientY: 0, ...modifiers, button: 0, buttons: 0, relatedTarget: null, movementX: 0, movementY: 0,
});
faro.mixin(MouseEvent.prototype, {
  ...pressed,
  get x() { return this.clientX; }, get y() { return this.clientY; },
  get pageX() { return this.clientX + G.scrollX; }, get pageY() { return this.clientY + G.scrollY; },
  get offsetX() { return offset(this)[0]; }, get offsetY() { return offset(this)[1]; },
  get layerX() { return Math.floor(offset(this)[2]); }, get layerY() { return Math.floor(offset(this)[3]); },
  get which() { return this.buttons || this.type !== 'mousemove' ? this.button + 1 : 0; },
  // Los de Internet Explorer: de dónde viene y a dónde va.
  get fromElement() { return elementOf(leaves(this) ? this.target : this.relatedTarget); }, get toElement() { return elementOf(leaves(this) ? this.relatedTarget : this.target); },
});
const leaves = (e) => e.type === 'mouseout' || e.type === 'mouseleave', elementOf = (v) => (v && faro.nodeKind(v) ? v : null);

// ---------------------------------------------------------------------- `init…Event`: rellenar uno ya creado

const { initEvent } = Event.prototype;
/** Pone los datos de un suceso que no se esté mandando. `at` es dónde empiezan los de su clase. */
const fill = (e, name, at, type, bubbles, cancelable, values) => {
  if (e.eventPhase) return;
  Reflect.apply(initEvent, e, [type, !!bubbles, !!cancelable]);
  for (const [i, value] of values) faro.change(e, name, at + i, value);
};
/** Los de `UIEvent` van delante en todas sus hijas. */
const fillUI = (e, brand, type, bubbles, cancelable, view = null, detail = 0) => fill(e, brand, 0, type, bubbles, cancelable, [[0, view], [1, Number(detail) | 0]]);
const required = (args, name, of) => { if (!args.length) throw new TypeError(`Failed to execute '${name}' on '${of}': 1 argument required, but only 0 present.`); };
faro.mixin(UIEvent.prototype, { initUIEvent(type, bubbles, cancelable, view, detail) { required(arguments, 'initUIEvent', 'UIEvent'); fillUI(this, 'UIEvent', type, bubbles, cancelable, view, detail); } });
faro.mixin(MouseEvent.prototype, {
  initMouseEvent(type, bubbles, cancelable, view = null, detail = 0, screenX = 0, screenY = 0, clientX = 0, clientY = 0, ctrlKey = false, altKey = false, shiftKey = false, metaKey = false, button = 0, relatedTarget = null) {
    required(arguments, 'initMouseEvent', 'MouseEvent');
    if (this.eventPhase) return;
    fillUI(this, 'MouseEvent', type, bubbles, cancelable, view, detail);
    const at = brands.get(UIEvent).count, values = [+screenX, +screenY, +clientX, +clientY, !!ctrlKey, !!shiftKey, !!altKey, !!metaKey, button << 16 >> 16];
    for (let i = 0; i < values.length; i++) faro.change(this, 'MouseEvent', at + i, values[i]);
    faro.change(this, 'MouseEvent', at + 10, relatedTarget);
  },
});
/** Los `offsetX`, `offsetY`, `layerX` y `layerY` de un suceso. */
const offset = (e) => {
  if (!faro.isElement(e.target)) return [e.clientX, e.clientY, e.pageX, e.pageY];
  const [x, y, left, top] = faro.eventOrigins(e.target);
  return [e.clientX - x, e.clientY - y, e.clientX - left, e.clientY - top];
};
const PointerEvent = event('PointerEvent', MouseEvent, {
  pointerId: 0, width: 1, height: 1, pressure: 0, tangentialPressure: 0, tiltX: 0, tiltY: 0, twist: 0, pointerType: '', isPrimary: false,
});
faro.mixin(PointerEvent.prototype, { getCoalescedEvents() { return [this]; }, getPredictedEvents() { return []; } });
const WheelEvent = event('WheelEvent', MouseEvent, { deltaX: 0, deltaY: 0, deltaZ: 0, deltaMode: 0, wheelDeltaX: 0, wheelDeltaY: 0 }, { wheelDeltaX: (v) => v | 0, wheelDeltaY: (v) => v | 0 });
constants(WheelEvent, { DOM_DELTA_PIXEL: 0, DOM_DELTA_LINE: 1, DOM_DELTA_PAGE: 2 });
const wheelAt = brands.get(MouseEvent).count, WHEEL = ['deltaX', 'deltaY', 'deltaZ', 'deltaMode', 'wheelDeltaX', 'wheelDeltaY'];
const turned = (e, key) => faro.need(e, 'WheelEvent', wheelAt + WHEEL.indexOf(key));
faro.mixin(WheelEvent.prototype, {
  // Si solo se da una de las dos cuentas, la otra sale de ella.
  get deltaX() { return turned(this, 'deltaX') || 0 - turned(this, 'wheelDeltaX'); }, get deltaY() { return turned(this, 'deltaY') || 0 - turned(this, 'wheelDeltaY'); },
  get wheelDeltaX() { return turned(this, 'wheelDeltaX') || turned(this, 'deltaX') | 0; }, get wheelDeltaY() { return turned(this, 'wheelDeltaY') || turned(this, 'deltaY') | 0; },
  get wheelDelta() { return this.wheelDeltaY || this.wheelDeltaX; },
});
event('DragEvent', MouseEvent, { dataTransfer: null });
const KeyboardEvent = event('KeyboardEvent', UIEvent, {
  key: '', code: '', location: 0, repeat: false, isComposing: false, ...modifiers, charCode: 0, keyCode: 0,
});
constants(KeyboardEvent, { DOM_KEY_LOCATION_STANDARD: 0, DOM_KEY_LOCATION_LEFT: 1, DOM_KEY_LOCATION_RIGHT: 2, DOM_KEY_LOCATION_NUMPAD: 3 });
faro.mixin(KeyboardEvent.prototype, {
  ...pressed, get which() { return this.keyCode || this.charCode; },
  // El quinto era `keyIdentifier`, que ya no está: como en Chromium, no va a ninguna parte.
  initKeyboardEvent(type, bubbles, cancelable, view = null, identifier = '', location = 0, ctrlKey = false, altKey = false, shiftKey = false, metaKey = false) {
    required(arguments, 'initKeyboardEvent', 'KeyboardEvent');
    if (this.eventPhase) return;
    fillUI(this, 'KeyboardEvent', type, bubbles, cancelable, view);
    const at = brands.get(UIEvent).count;
    for (const [i, value] of [[2, location >>> 0], [5, !!ctrlKey], [6, !!shiftKey], [7, !!altKey], [8, !!metaKey]]) faro.change(this, 'KeyboardEvent', at + i, value);
  },
});
event('FocusEvent', UIEvent, { relatedTarget: null });
const InputEvent = event('InputEvent', UIEvent, { data: null, isComposing: false, inputType: '', dataTransfer: null }, { data: (v) => (v === null ? null : String(v)) });
/** Lo que va a cambiar cada `beforeinput` de un texto editable. Lo pone quien lo manda. */
const affected = new WeakMap();
faro.targetRanges = (event, ranges) => { affected.set(event, ranges); };
faro.mixin(InputEvent.prototype, { getTargetRanges() { faro.need(this, 'InputEvent'); const own = affected.get(this); return own ? own.slice() : []; } });
const CompositionEvent = event('CompositionEvent', UIEvent, { data: '' });
faro.mixin(CompositionEvent.prototype, {
  initCompositionEvent(type, bubbles, cancelable, view = null, data = '') {
    required(arguments, 'initCompositionEvent', 'CompositionEvent');
    if (this.eventPhase) return;
    fillUI(this, 'CompositionEvent', type, bubbles, cancelable, view);
    faro.change(this, 'CompositionEvent', brands.get(UIEvent).count, String(data));
  },
});
const CustomEvent = event('CustomEvent', Event, { detail: null });
faro.mixin(CustomEvent.prototype, { initCustomEvent(type, bubbles, cancelable, detail = null) { this.initEvent(type, bubbles, cancelable); faro.change(this, 'CustomEvent', 0, detail); } });
event('ErrorEvent', Event, { message: '', filename: '', lineno: 0, colno: 0, error: undefined });
event('PromiseRejectionEvent', Event, { promise: null, reason: undefined });
event('ProgressEvent', Event, { lengthComputable: false, loaded: 0, total: 0 });
const MessageEvent = event('MessageEvent', Event, { data: null, origin: '', lastEventId: '', source: null, ports: [] });
faro.mixin(MessageEvent.prototype, {
  initMessageEvent(type, bubbles = false, cancelable = false, data = null, origin = '', lastEventId = '', source = null, ports = []) {
    required(arguments, 'initMessageEvent', 'MessageEvent');
    fill(this, 'MessageEvent', 0, type, bubbles, cancelable, [[0, data], [1, String(origin)], [2, String(lastEventId)], [3, source], [4, Object.freeze([...ports])]]);
  },
});
event('PopStateEvent', Event, { state: null, hasUAVisualTransition: false });
event('HashChangeEvent', Event, { oldURL: '', newURL: '' });
event('PageTransitionEvent', Event, { persisted: false });
const StorageEvent = event('StorageEvent', Event, { key: null, oldValue: null, newValue: null, url: '', storageArea: null });
faro.mixin(StorageEvent.prototype, {
  initStorageEvent(type, bubbles = false, cancelable = false, key = null, oldValue = null, newValue = null, url = '', storageArea = null) {
    required(arguments, 'initStorageEvent', 'StorageEvent');
    const text = (v) => (v === null ? null : String(v));
    fill(this, 'StorageEvent', 0, type, bubbles, cancelable, [[0, text(key)], [1, text(oldValue)], [2, text(newValue)], [3, String(url)], [4, storageArea]]);
  },
});
event('SubmitEvent', Event, { submitter: null });
event('FormDataEvent', Event, { formData: null });
event('ToggleEvent', Event, { oldState: '', newState: '', source: null });
event('AnimationEvent', Event, { animationName: '', elapsedTime: 0, pseudoElement: '' });
event('TransitionEvent', Event, { propertyName: '', elapsedTime: 0, pseudoElement: '' });
event('MediaQueryListEvent', Event, { media: '', matches: false });
event('ClipboardEvent', Event, { clipboardData: null });
event('CloseEvent', Event, { wasClean: false, code: 0, reason: '' });
faro.properties(event('BeforeUnloadEvent', Event, { returnValue: '' }, { returnValue: () => '' }).prototype, {
  returnValue: { get() { return faro.need(this, 'BeforeUnloadEvent'); }, set(v) { faro.change(this, 'BeforeUnloadEvent', 0, String(v)); } },
});
/** Verdadero si la página avisa de que se perdería algo al irse. */
faro.hook('mindsLeaving', () => { const e = new Events.BeforeUnloadEvent('beforeunload', { cancelable: true }); return !faro.dispatch(G, e) || e.returnValue !== ''; });
event('TouchEvent', UIEvent, { touches: [], targetTouches: [], changedTouches: [], ...modifiers });

/** Crea un suceso, lo marca como del navegador y lo manda. */
faro.fire = (target, name, C = Event, init = {}) => faro.dispatch(target, new C(name, init));

// ---------------------------------------------------------------------- propiedades `on…`

// Sin los de tocar: muchas páginas miran si están para saber si la pantalla es táctil.
const COMMON = [
  'abort', 'animationcancel', 'animationend', 'animationiteration', 'animationstart', 'auxclick', 'beforeinput', 'beforetoggle', 'blur',
  'cancel', 'canplay', 'canplaythrough', 'change', 'click', 'close', 'contextmenu', 'copy', 'cut', 'dblclick', 'drag', 'dragend', 'dragenter',
  'dragleave', 'dragover', 'dragstart', 'drop', 'durationchange', 'ended', 'error', 'focus', 'formdata', 'gotpointercapture', 'input', 'invalid',
  'keydown', 'keypress', 'keyup', 'load', 'loadeddata', 'loadedmetadata', 'loadstart', 'lostpointercapture', 'mousedown', 'mouseenter',
  'mouseleave', 'mousemove', 'mouseout', 'mouseover', 'mouseup', 'mousewheel', 'paste', 'pause', 'play', 'playing', 'pointercancel', 'pointerdown',
  'pointerenter', 'pointerleave', 'pointermove', 'pointerout', 'pointerover', 'pointerup', 'progress', 'ratechange', 'reset', 'resize', 'scroll',
  'scrollend', 'seeked', 'seeking', 'select', 'selectionchange', 'selectstart', 'slotchange', 'stalled', 'submit', 'suspend', 'timeupdate',
  'toggle', 'transitioncancel', 'transitionend', 'transitionrun', 'transitionstart',
  'volumechange', 'waiting', 'wheel',
];
const WINDOW = [
  'afterprint', 'beforeprint', 'beforeunload', 'hashchange', 'languagechange', 'message', 'messageerror', 'offline', 'online', 'pagehide',
  'pageshow', 'popstate', 'rejectionhandled', 'storage', 'unhandledrejection', 'unload',
];
faro.handlers(HTMLElement.prototype, COMMON);
faro.handlers(SVGElement.prototype, COMMON);
faro.handlers(Document.prototype, [...COMMON, 'readystatechange', 'visibilitychange', 'DOMContentLoaded'.toLowerCase()]);
faro.handlers(G, [...COMMON, ...WINDOW]);
faro.windowEvents = [...WINDOW, 'blur', 'error', 'focus', 'load', 'resize', 'scroll'];

// ---------------------------------------------------------------------- errores sin capturar

let isReporting = false;
const tellError = (message, filename, lineno, colno, error) => {
  if (isReporting) return false;
  isReporting = true;
  try { return !faro.fire(G, 'error', Events.ErrorEvent, { message, filename, lineno, colno, error, cancelable: true }); } finally { isReporting = false; }
};
faro.hook('error', tellError);
/** Un aviso del navegador que la página recibe como un error, aunque no lo haya lanzado nadie. A la consola no va. */
faro.pageError = (message) => { tellError(message, location.href, 0, 0, null); };
faro.hook('rejection', (promise, reason) => !faro.fire(G, 'unhandledrejection', Events.PromiseRejectionEvent, { promise, reason, cancelable: true }));

// ---------------------------------------------------------------------- AbortController

const made = Symbol('señal'), signalOf = (s) => faro.need(s, 'AbortSignal');
/** Lo de una señal, o `undefined` si no lo es. También las de otro marco. */
faro.signalOf = (v) => faro.peek(v, 'AbortSignal');
class AbortSignal extends EventTarget {
  constructor(key) {
    if (key !== made) throw new TypeError("Failed to construct 'AbortSignal': Illegal constructor");
    super();
    faro.store(this, 'AbortSignal', { isAborted: false, reason: undefined, works: [] });
  }
  get aborted() { return signalOf(this).isAborted; }
  get reason() { return signalOf(this).reason; }
  throwIfAborted() { const s = signalOf(this); if (s.isAborted) throw s.reason; }
  static abort(reason) { const s = new AbortSignal(made); abort(s, reason); return s; }
  static timeout(ms) {
    const s = new AbortSignal(made);
    setTimeout(() => abort(s, new DOMException('signal timed out', 'TimeoutError')), ms);
    return s;
  }
  static any(signals) {
    const out = new AbortSignal(made), own = signalOf(out), all = [...signals];
    for (const other of all) if (!faro.signalOf(other)) throw new TypeError("Failed to execute 'any' on 'AbortSignal': Failed to convert value to 'AbortSignal'.");
    const done = all.find((s) => signalOf(s).isAborted);
    if (done) { own.isAborted = true; own.reason = signalOf(done).reason; return out; }
    for (const other of all) onAbort(other, () => abort(out, signalOf(other).reason));
    return out;
  }
}
/** Avisa cuando se active una señal. Devuelve cómo dejar de esperarla. */
const onAbort = (signal, work) => {
  const { works } = signalOf(signal);
  works[works.length] = work;
  return () => { for (let i = 0; i < works.length; i++) if (works[i] === work) works[i] = null; while (works.length && works[works.length - 1] === null) works.length--; };
};
const abort = (signal, reason = new DOMException('signal is aborted without reason', 'AbortError')) => {
  const own = signalOf(signal);
  if (own.isAborted) return;
  const { works } = own;
  own.isAborted = true; own.reason = reason; own.works = [];
  for (let i = 0; i < works.length; i++) works[i]?.();
  faro.fire(signal, 'abort');
};
faro.handlers(AbortSignal.prototype, ['abort']);
class AbortController {
  constructor() { faro.store(this, 'AbortController', new AbortSignal(made)); }
  get signal() { return faro.need(this, 'AbortController'); }
  abort(reason) { abort(faro.need(this, 'AbortController'), reason); }
}
expose(AbortSignal, AbortController);
faro.onAbort = onAbort;
/** Lo que hay que dejar de oír con cada señal. Una puede durar toda la página, y no por eso se queda todo lo que se oía con ella. */
const hearers = new WeakMap(), { removeEventListener } = EventTarget.prototype;
faro.hook('removeOnAbort', (signal, target, type, callback, capture) => {
  let all = hearers.get(signal);
  if (!all) {
    hearers.set(signal, all = new faro.LooseMap());
    onAbort(signal, () => {
      const targets = all.keys();
      for (let i = 0; i < targets.length; i++) { const list = all.get(targets[i]); for (let j = 0; j < list.length; j++) Reflect.apply(removeEventListener, targets[i], list[j]); }
    });
  }
  const list = all.get(target), args = [type, callback, capture];
  if (!list) { all.set(target, [args]); return; }
  for (let i = 0; i < list.length; i++) if (list[i][0] === type && list[i][1] === callback && list[i][2] === capture) return;
  list[list.length] = args;
});
