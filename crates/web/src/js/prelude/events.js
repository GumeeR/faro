// Las clases de sucesos y las propiedades `on…`.
const G = globalThis, { expose, constants } = faro;

/** Crea una clase de suceso cuyos datos salen tal cual de lo que se le pasa al construirla. */
const event = (name, Base, defaults, convert = {}) => {
  const c = { [name]: class extends Base {
    constructor(type, init) {
      if (!arguments.length) throw new TypeError(`Failed to construct '${name}': 1 argument required, but only 0 present.`);
      super(type, init);
      const own = {};
      for (const key in defaults) {
        const given = init?.[key];
        own[key] = given === undefined ? defaults[key] : (convert[key] ?? kinds[typeof defaults[key]] ?? same)(given);
      }
      data.set(this, Object.assign(data.get(this) ?? {}, own));
    }
  } }[name];
  for (const key in defaults)
    Object.defineProperty(c.prototype, key, { get() { return data.get(this)?.[key] ?? defaults[key]; }, configurable: true, enumerable: true });
  expose(c);
  return c;
};
faro.event = event;
const data = new WeakMap(), same = (v) => v;
const kinds = { number: Number, string: String, boolean: Boolean };

const UIEvent = event('UIEvent', Event, { view: null, detail: 0 });
faro.mixin(UIEvent.prototype, { get which() { return data.get(this)?.which ?? 0; }, get sourceCapabilities() { return null; } });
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
  get layerX() { return this.offsetX; }, get layerY() { return this.offsetY; },
  get which() { return this.buttons || this.type !== 'mousemove' ? this.button + 1 : 0; },
});
const offset = (e) => {
  if (!faro.isElement(e.target)) return [e.clientX, e.clientY];
  const [x, y] = faro.rect(e.target), [left, top] = faro.client(e.target);
  return [e.clientX - x - left, e.clientY - y - top];
};
const PointerEvent = event('PointerEvent', MouseEvent, {
  pointerId: 0, width: 1, height: 1, pressure: 0, tangentialPressure: 0, tiltX: 0, tiltY: 0, twist: 0, pointerType: '', isPrimary: false,
});
faro.mixin(PointerEvent.prototype, { getCoalescedEvents() { return [this]; }, getPredictedEvents() { return []; } });
const WheelEvent = event('WheelEvent', MouseEvent, { deltaX: 0, deltaY: 0, deltaZ: 0, deltaMode: 0, wheelDeltaX: 0, wheelDeltaY: 0 }, { wheelDeltaX: (v) => v | 0, wheelDeltaY: (v) => v | 0 });
constants(WheelEvent, { DOM_DELTA_PIXEL: 0, DOM_DELTA_LINE: 1, DOM_DELTA_PAGE: 2 });
const turned = (e, key) => data.get(e)?.[key] ?? 0;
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
faro.mixin(KeyboardEvent.prototype, { ...pressed, get which() { return this.keyCode || this.charCode; } });
event('FocusEvent', UIEvent, { relatedTarget: null });
event('InputEvent', UIEvent, { data: null, isComposing: false, inputType: '', dataTransfer: null }, { data: (v) => (v === null ? null : String(v)) });
event('CompositionEvent', UIEvent, { data: '' });
const CustomEvent = event('CustomEvent', Event, { detail: null });
faro.mixin(CustomEvent.prototype, { initCustomEvent(type, bubbles, cancelable, detail = null) { this.initEvent(type, bubbles, cancelable); data.get(this).detail = detail; } });
event('ErrorEvent', Event, { message: '', filename: '', lineno: 0, colno: 0, error: undefined });
event('PromiseRejectionEvent', Event, { promise: null, reason: undefined });
event('ProgressEvent', Event, { lengthComputable: false, loaded: 0, total: 0 });
event('MessageEvent', Event, { data: null, origin: '', lastEventId: '', source: null, ports: [] });
event('PopStateEvent', Event, { state: null, hasUAVisualTransition: false });
event('HashChangeEvent', Event, { oldURL: '', newURL: '' });
event('PageTransitionEvent', Event, { persisted: false });
event('StorageEvent', Event, { key: null, oldValue: null, newValue: null, url: '', storageArea: null });
event('SubmitEvent', Event, { submitter: null });
event('FormDataEvent', Event, { formData: null });
event('ToggleEvent', Event, { oldState: '', newState: '' });
event('AnimationEvent', Event, { animationName: '', elapsedTime: 0, pseudoElement: '' });
event('TransitionEvent', Event, { propertyName: '', elapsedTime: 0, pseudoElement: '' });
event('MediaQueryListEvent', Event, { media: '', matches: false });
event('ClipboardEvent', Event, { clipboardData: null });
event('CloseEvent', Event, { wasClean: false, code: 0, reason: '' });
const warnings = new WeakMap();
Object.defineProperty(event('BeforeUnloadEvent', Event, {}).prototype, 'returnValue', { configurable: true, enumerable: true, get() { return warnings.get(this) ?? ''; }, set(v) { warnings.set(this, String(v)); } });
/** Verdadero si la página avisa de que se perdería algo al irse. */
faro.hook('mindsLeaving', () => { const e = new G.BeforeUnloadEvent('beforeunload', { cancelable: true }); return !faro.dispatch(G, e) || e.returnValue !== ''; });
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
faro.handlers = (target, names, find = (o) => o) => {
  for (const name of names)
    Object.defineProperty(target, 'on' + name, {
      configurable: true, enumerable: true,
      get() { return faro.handler(find(this ?? G), name); },
      set(v) { faro.setHandler(find(this ?? G), name, typeof v === 'function' || (v && typeof v === 'object') ? v : null); },
    });
};
faro.handlers(HTMLElement.prototype, COMMON);
faro.handlers(SVGElement.prototype, COMMON);
faro.handlers(Document.prototype, [...COMMON, 'readystatechange', 'visibilitychange', 'DOMContentLoaded'.toLowerCase()]);
faro.handlers(G, [...COMMON, ...WINDOW]);
faro.windowEvents = [...WINDOW, 'blur', 'error', 'focus', 'load', 'resize', 'scroll'];

// ---------------------------------------------------------------------- errores sin capturar

let isReporting = false;
faro.hook('error', (message, filename, lineno, colno, error) => {
  if (isReporting) return false;
  isReporting = true;
  try { return !faro.fire(G, 'error', G.ErrorEvent, { message, filename, lineno, colno, error, cancelable: true }); } finally { isReporting = false; }
});
faro.hook('rejection', (promise, reason) => !faro.fire(G, 'unhandledrejection', G.PromiseRejectionEvent, { promise, reason, cancelable: true }));

// ---------------------------------------------------------------------- AbortController

const reasons = new WeakMap(), followers = new WeakMap(), made = Symbol('señal');
class AbortSignal extends EventTarget {
  constructor(key) { if (key !== made) throw new TypeError('Illegal constructor'); super(); }
  get aborted() { return reasons.has(this); }
  get reason() { return reasons.get(this); }
  throwIfAborted() { if (this.aborted) throw this.reason; }
  static abort(reason) { const s = new AbortSignal(made); abort(s, reason); return s; }
  static timeout(ms) {
    const s = new AbortSignal(made);
    setTimeout(() => abort(s, new DOMException('signal timed out', 'TimeoutError')), ms);
    return s;
  }
  static any(signals) {
    const s = new AbortSignal(made);
    const all = [...signals], done = all.find((o) => o.aborted);
    if (done) { reasons.set(s, done.reason); return s; }
    for (const other of all) onAbort(other, () => abort(s, other.reason));
    return s;
  }
}
/** Avisa cuando se active una señal. Devuelve cómo dejar de esperarla. */
const onAbort = (signal, work) => {
  followers.has(signal) || followers.set(signal, []);
  followers.get(signal).push(work);
  return () => { const works = followers.get(signal), at = works?.indexOf(work) ?? -1; if (at >= 0) works.splice(at, 1); };
};
const abort = (signal, reason = new DOMException('signal is aborted without reason', 'AbortError')) => {
  if (signal.aborted) return;
  reasons.set(signal, reason);
  const works = followers.get(signal) ?? [];
  followers.delete(signal);
  works.forEach((work) => work());
  faro.fire(signal, 'abort');
};
faro.handlers(AbortSignal.prototype, ['abort']);
class AbortController {
  #signal = new AbortSignal(made);
  get signal() { return this.#signal; }
  abort(reason) { abort(this.#signal, reason); }
}
expose(AbortSignal, AbortController);
faro.onAbort = onAbort;
faro.hook('removeOnAbort', (signal, target, type, callback, capture) => onAbort(signal, () => target.removeEventListener(type, callback, capture)));
