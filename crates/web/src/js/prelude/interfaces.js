// Clases que las páginas dan por hechas aunque casi nunca las usen: muchas librerías las miran o las amplían nada más empezar, y sin ellas no arrancan.
const G = globalThis, { expose, mixin, event } = faro, forbidden = (name) => { throw new TypeError(`Failed to construct '${name}': Illegal constructor`); };
/** Una clase que la página no puede crear. */
const closed = (name, Base, members = {}) => {
  const c = Base
    ? { [name]: class extends Base { constructor() { forbidden(name); } } }[name]
    : { [name]: class { constructor() { forbidden(name); } } }[name];
  mixin(c.prototype, members);
  expose(c);
  return c;
};
/** Da clase a un objeto que ya existe. */
const dress = (object, c) => Object.setPrototypeOf(object, c.prototype);
/** Un objeto de una clase cerrada. Los que reciben sucesos tienen que nacer como tales. */
const only = (c, members = {}) => {
  const isTarget = c.prototype instanceof EventTarget, o = isTarget ? Object.setPrototypeOf(new EventTarget(), c.prototype) : Object.create(c.prototype);
  mixin(o, members); return o;
};
const node = (name, Base, members) => { const c = closed(name, Base, members); faro.register(name, c.prototype); return c; };

// ---------------------------------------------------------------------- nodos

node('CDATASection', Text);
for (const n of ['Animate', 'AnimateMotion', 'AnimateTransform', 'Set']) node(`SVG${n}Element`, G.SVGAnimationElement ?? node('SVGAnimationElement', SVGElement, {
  get targetElement() { return this.parentElement; }, getStartTime() { return 0; }, getCurrentTime() { return 0; }, getSimpleDuration() { return 0; }, beginElement() {}, beginElementAt() {}, endElement() {}, endElementAt() {},
}));
for (const n of ['LinearGradient', 'RadialGradient']) node(`SVG${n}Element`, G.SVGGradientElement ?? node('SVGGradientElement', SVGElement));
for (const n of ['A', 'B', 'G', 'R']) node(`SVGFEFunc${n}Element`, G.SVGComponentTransferFunctionElement ?? node('SVGComponentTransferFunctionElement', SVGElement));
for (const n of ['ClipPath', 'Desc', 'Filter', 'Marker', 'Mask', 'Metadata', 'MPath', 'Pattern', 'Stop', 'View', 'FEBlend', 'FEColorMatrix', 'FEComponentTransfer', 'FEComposite', 'FEConvolveMatrix', 'FEDiffuseLighting', 'FEDisplacementMap', 'FEDistantLight', 'FEDropShadow', 'FEFlood', 'FEGaussianBlur', 'FEImage', 'FEMerge', 'FEMergeNode', 'FEMorphology', 'FEOffset', 'FEPointLight', 'FESpecularLighting', 'FESpotLight', 'FETile', 'FETurbulence'])
  node(`SVG${n}Element`, SVGElement);
for (const n of ['ForeignObject', 'Switch']) node(`SVG${n}Element`, SVGGraphicsElement);
node('MathMLElement', Element);
for (const n of ['Directory', 'Frame', 'FrameSet', 'Marquee']) node(`HTML${n}Element`, HTMLElement);

const implementation = dress(document.implementation, closed('DOMImplementation'));
for (const n of ['createHTMLDocument', 'createDocument', 'createDocumentType', 'hasFeature']) {
  DOMImplementation.prototype[n] = implementation[n];
  delete implementation[n];
}
/** Lo que solo se puede escribir en XML se crea leyéndolo. */
const parsed = (d, source, find) => { const from = faro.parseXml(source); return typeof from === 'string' ? null : d.adoptNode(find(from)); };
mixin(Document.prototype, {
  createProcessingInstruction(target, data) {
    [target, data] = [String(target), String(data)];
    const made = data.includes('?>') ? null : parsed(this, `<?${target} ${data}?><x/>`, (x) => x.firstChild);
    if (!made || made.nodeType !== 7) faro.fail('InvalidCharacterError', `Failed to execute 'createProcessingInstruction' on 'Document': ${data.includes('?>') ? `The data provided ('${data}') contains '?>'.` : `The target provided ('${target}') is not a valid name.`}`);
    return made;
  },
  createCDATASection(data) {
    data = String(data);
    if (this.contentType === 'text/html') faro.fail('NotSupportedError', "Failed to execute 'createCDATASection' on 'Document': This operation is not supported for HTML documents.");
    if (data.includes(']]>')) faro.fail('InvalidCharacterError', "Failed to execute 'createCDATASection' on 'Document': String cannot contain ']]>' since that is the end delimiter of a CData section.");
    return parsed(this, `<x><![CDATA[${data}]]></x>`, (x) => x.documentElement.firstChild);
  },
});
/** `document.all`: todos los elementos, en un objeto que se hace pasar por `undefined`. */
class HTMLAllCollection { constructor() { forbidden('HTMLAllCollection'); } }
expose(HTMLAllCollection);
const NAMED = new Set(['A', 'BUTTON', 'EMBED', 'FORM', 'FRAME', 'FRAMESET', 'IFRAME', 'IMG', 'INPUT', 'MAP', 'META', 'OBJECT', 'SELECT', 'TEXTAREA']);
const everything = (d) => {
  const all = d.getElementsByTagName('*'), base = Object.create(HTMLAllCollection.prototype);
  const named = (n) => { if (n === '') return null; const found = [...all].filter((e) => e.id === n || (NAMED.has(e.tagName) && e.getAttribute('name') === n)); return found.length > 1 ? Object.setPrototypeOf(found, HTMLCollection.prototype) : found[0] ?? null; };
  const item = (k) => (k === undefined ? null : String(k >>> 0) === String(k) ? all[k] ?? null : named(String(k)));
  const members = { item, namedItem: (n) => named(String(n)), [Symbol.iterator]: () => [...all][Symbol.iterator]() };
  const own = (k) => (typeof k === 'string' ? item(k) : null);
  return faro.passForUndefined(new Proxy(function () {}, {
    apply: (t, self, args) => item(args[0]), getPrototypeOf: () => HTMLAllCollection.prototype,
    get: (t, k) => (k === 'length' ? all.length : Object.hasOwn(members, k) ? members[k] : own(k) ?? base[k]),
    has: (t, k) => k === 'length' || k in members || k in base || own(k) !== null, set: () => false, defineProperty: () => false, deleteProperty: (t, k) => own(k) === null,
  }));
};
const alls = new WeakMap();
mixin(Document.prototype, { get all() { if (!alls.has(this)) alls.set(this, everything(this)); return alls.get(this); } });
class DOMStringList extends Array { item(i) { return this[i] ?? null; } contains(s) { return this.includes(String(s)); } }
class DOMQuad {
  constructor(...p) { for (let i = 0; i < 4; i++) this[`p${i + 1}`] = DOMPoint.fromPoint(p[i]); }
  static fromRect({ x = 0, y = 0, width: w = 0, height: h = 0 } = {}) { return new DOMQuad({ x, y }, { x: x + w, y }, { x: x + w, y: y + h }, { x, y: y + h }); }
  static fromQuad(q = {}) { return new DOMQuad(q.p1, q.p2, q.p3, q.p4); }
  getBounds() { const all = [this.p1, this.p2, this.p3, this.p4], xs = all.map((p) => p.x), ys = all.map((p) => p.y), x = Math.min(...xs), y = Math.min(...ys); return new DOMRect(x, y, Math.max(...xs) - x, Math.max(...ys) - y); }
  toJSON() { const { p1, p2, p3, p4 } = this; return { p1, p2, p3, p4 }; }
}
expose(DOMStringList, DOMQuad);

// ---------------------------------------------------------------------- sucesos

event('CommandEvent', Event, { source: null, command: '' });
event('BlobEvent', Event, { data: null, timecode: 0 });
event('SecurityPolicyViolationEvent', Event, { documentURI: '', referrer: '', blockedURI: '', violatedDirective: '', effectiveDirective: '', originalPolicy: '', sourceFile: '', sample: '', disposition: 'enforce', statusCode: 0, lineNumber: 0, columnNumber: 0 });
event('DeviceMotionEvent', Event, { acceleration: null, accelerationIncludingGravity: null, rotationRate: null, interval: 0 });
event('DeviceOrientationEvent', Event, { alpha: null, beta: null, gamma: null, absolute: false });
event('GamepadEvent', Event, { gamepad: null });
event('TrackEvent', Event, { track: null });
event('TaskPriorityChangeEvent', Event, { previousPriority: 'user-visible' });

// ---------------------------------------------------------------------- la ventana

class External { AddSearchProvider() {} IsSearchProviderInstalled() {} }
expose(External);
dress(G.external, External);
const Bar = closed('BarProp', null, { get visible() { return true; } });
G.locationbar = only(Bar);
for (const n of ['menubar', 'personalbar', 'scrollbars', 'statusbar', 'toolbar']) G[n] = only(Bar);
if (G.screen) {
  const turned = G.screen.orientation, Turned = closed('ScreenOrientation', EventTarget);
  faro.handlers(Turned.prototype, ['change']);
  G.screen = only(closed('Screen', EventTarget), G.screen);
  G.screen.orientation = only(Turned, turned ?? { type: 'landscape-primary', angle: 0 });
}
G.WebKitMutationObserver = MutationObserver;
G.webkitRequestAnimationFrame = G.requestAnimationFrame;
G.webkitCancelAnimationFrame = G.cancelAnimationFrame;
G.captureEvents = G.releaseEvents = () => {};
class IdleDeadline { #until; #late; constructor(until, late) { if (typeof until !== 'number') forbidden('IdleDeadline'); this.#until = until; this.#late = late; } get didTimeout() { return this.#late; } timeRemaining() { return Math.max(0, this.#until - faro.now()); } }
expose(IdleDeadline);
G.requestIdleCallback = (f) => G.setTimeout(() => f(new IdleDeadline(faro.now() + 50, false)), 1);

/** `scheduler`: tareas por orden de importancia. */
const ORDER = ['user-blocking', 'user-visible', 'background'], tasks = [];
const work = () => {
  let best = -1;
  for (let i = 0; i < tasks.length; i++) if (best < 0 || tasks[i].rank() < tasks[best].rank()) best = i;
  if (best >= 0) tasks.splice(best, 1)[0].run();
};
class TaskSignal extends AbortSignal { constructor() { forbidden('TaskSignal'); } get priority() { return priorities.get(this) ?? 'user-visible'; } }
faro.handlers(TaskSignal.prototype, ['prioritychange']);
const priorities = new WeakMap();
class TaskController extends AbortController {
  constructor({ priority = 'user-visible' } = {}) { super(); Object.setPrototypeOf(this.signal, TaskSignal.prototype); this.setPriority(priority, true); }
  setPriority(p, isNew) {
    if (!ORDER.includes(p)) throw new TypeError(`Failed to execute 'setPriority' on 'TaskController': The provided value '${p}' is not a valid enum value of type TaskPriority.`);
    const previousPriority = this.signal.priority; priorities.set(this.signal, p);
    if (isNew !== true && p !== previousPriority) this.signal.dispatchEvent(new TaskPriorityChangeEvent('prioritychange', { previousPriority }));
  }
}
class Scheduler {
  postTask(f, { signal, priority, delay = 0 } = {}) {
    return new Promise((ok, no) => {
      if (signal?.aborted) return no(signal.reason);
      const task = { rank: () => ORDER.indexOf(priority ?? signal?.priority ?? 'user-visible'), run() { signal?.removeEventListener('abort', stop); try { ok(f()); } catch (e) { no(e); } } };
      const stop = () => { const i = tasks.indexOf(task); if (i >= 0) tasks.splice(i, 1); G.clearTimeout(timer); no(signal.reason); };
      signal?.addEventListener('abort', stop, { once: true });
      const start = () => { tasks.push(task); faro.queueTask(work); };
      const timer = delay > 0 ? G.setTimeout(start, delay) : (start(), 0);
    });
  }
  yield() { return this.postTask(() => {}, { priority: 'user-blocking' }); }
}
expose(TaskSignal, TaskController, Scheduler);
G.scheduler = new Scheduler();

// ---------------------------------------------------------------------- textos de confianza

const kinds = {};
for (const name of ['HTML', 'Script', 'ScriptURL']) {
  const c = { [`Trusted${name}`]: class { #text; constructor(key, text) { if (key !== kinds) forbidden(`Trusted${name}`); this.#text = text; } toString() { return this.#text; } toJSON() { return this.#text; } static is(v) { return v !== null && typeof v === 'object' && #text in v; } } }[`Trusted${name}`];
  kinds[name] = [c, c.is]; delete c.is; expose(c);
}
class TrustedTypePolicy {
  #rules;
  constructor(key, name, rules) { if (key !== kinds) forbidden('TrustedTypePolicy'); this.#rules = rules; Object.defineProperty(this, 'name', { value: name, enumerable: true }); }
  #make(kind, args) {
    const rule = this.#rules[`create${kind}`];
    if (typeof rule !== 'function') throw new TypeError(`Failed to execute 'create${kind}' on 'TrustedTypePolicy': Policy ${this.name}'s TrustedTypePolicyOptions did not specify a 'create${kind}' member.`);
    const made = rule(...args); return new kinds[kind][0](kinds, made == null ? '' : String(made));
  }
  createHTML(...a) { return this.#make('HTML', a); } createScript(...a) { return this.#make('Script', a); } createScriptURL(...a) { return this.#make('ScriptURL', a); }
}
class TrustedTypePolicyFactory extends EventTarget {
  #main = null;
  createPolicy(name, rules = {}) {
    name = String(name);
    if (name === 'default' && this.#main) throw new TypeError("Failed to execute 'createPolicy' on 'TrustedTypePolicyFactory': Policy with name \"default\" already exists.");
    const policy = new TrustedTypePolicy(kinds, name, rules); if (name === 'default') this.#main = policy; return policy;
  }
  get defaultPolicy() { return this.#main; } get emptyHTML() { return empty.html; } get emptyScript() { return empty.script; }
  isHTML(v) { return kinds.HTML[1](v); } isScript(v) { return kinds.Script[1](v); } isScriptURL(v) { return kinds.ScriptURL[1](v); }
  getAttributeType() { return null; } getPropertyType() { return null; }
}
const empty = { html: new TrustedHTML(kinds, ''), script: new TrustedScript(kinds, '') };
expose(TrustedTypePolicy, TrustedTypePolicyFactory);
G.trustedTypes = new TrustedTypePolicyFactory();

// ---------------------------------------------------------------------- cambios de vista

/** Sin el efecto: se pasa de una vista a otra de golpe, que es lo que la norma permite hacer. */
class ViewTransition {
  #types; constructor(key, types) { if (key !== kinds) forbidden('ViewTransition'); this.#types = new Set(types); } get types() { return this.#types; } skipTransition() {}
}
expose(ViewTransition);
Document.prototype.startViewTransition = function (how) {
  const update = typeof how === 'function' ? how : how?.update, out = new ViewTransition(kinds, how?.types ?? []);
  const done = new Promise((ok) => faro.requestFrame(() => ok())).then(() => update?.());
  const shown = done.then(() => {});
  shown.catch(() => {});
  for (const [name, value] of [['updateCallbackDone', shown], ['ready', shown], ['finished', shown]]) Object.defineProperty(out, name, { value, enumerable: true });
  return out;
};

// ---------------------------------------------------------------------- medidas de la carga

const entryOf = new WeakMap(), PerformanceEntry = closed('PerformanceEntry', null, { toJSON() { const out = {}; for (const k in this) if (typeof this[k] !== 'function') out[k] = this[k]; return out; } });
for (const n of ['name', 'entryType', 'startTime', 'duration']) Object.defineProperty(PerformanceEntry.prototype, n, { get() { return entryOf.get(this)?.[n]; }, enumerable: true, configurable: true });
const entryClass = (name, Base = PerformanceEntry, more = []) => { const c = closed(name, Base); for (const n of more) Object.defineProperty(c.prototype, n, { get() { return entryOf.get(this)?.[n]; }, enumerable: true, configurable: true }); return c; };
const Mark = entryClass('PerformanceMark', PerformanceEntry, ['detail']), Measure = entryClass('PerformanceMeasure', PerformanceEntry, ['detail']);
const FETCHED = ['workerStart', 'redirectStart', 'redirectEnd', 'fetchStart', 'domainLookupStart', 'domainLookupEnd', 'connectStart', 'secureConnectionStart', 'connectEnd', 'requestStart', 'responseStart', 'responseEnd'];
const LOADED = ['unloadEventStart', 'unloadEventEnd', 'domInteractive', 'domContentLoadedEventStart', 'domContentLoadedEventEnd', 'domComplete', 'loadEventStart', 'loadEventEnd'];
const Resource = entryClass('PerformanceResourceTiming', PerformanceEntry, ['initiatorType', 'nextHopProtocol', ...FETCHED, 'transferSize', 'encodedBodySize', 'decodedBodySize', 'responseStatus', 'serverTiming']);
const Navigation = entryClass('PerformanceNavigationTiming', Resource, [...LOADED, 'type', 'redirectCount', 'activationStart']);
const make = (c, data) => { const e = Object.create(c.prototype); entryOf.set(e, data); return e; };
const times = Object.fromEntries([...FETCHED, ...LOADED].map((n) => [n, 0]));
const own = { name: faro.pageUrl(), entryType: 'navigation', startTime: 0, get duration() { return times.loadEventEnd; }, initiatorType: 'navigation', nextHopProtocol: '', transferSize: 0, encodedBodySize: 0, decodedBodySize: 0, responseStatus: 200, serverTiming: [], type: 'navigate', redirectCount: 0, activationStart: 0 };
for (const n in times) Object.defineProperty(own, n, { get: () => times[n], enumerable: true });
const stamp = (...names) => { const now = faro.now(); for (const n of names) if (!times[n]) times[n] = now; };
stamp('responseStart', 'responseEnd', 'requestStart');
if (!faro.isWorker()) {
  document.addEventListener('readystatechange', () => { if (document.readyState === 'interactive') stamp('domInteractive', 'domContentLoadedEventStart'); if (document.readyState === 'complete') stamp('domComplete', 'loadEventStart'); });
  G.addEventListener('DOMContentLoaded', () => stamp('domContentLoadedEventEnd'));
  G.addEventListener('load', () => faro.queueTask(() => { stamp('loadEventEnd'); announce([navigation]); }));
}
const navigation = make(Navigation, own), all = [navigation], watchers = new Set();
const TYPES = ['mark', 'measure', 'navigation', 'paint'];
const inOrder = (list) => list.sort((a, b) => a.startTime - b.startTime);
const announce = (list) => { for (const w of watchers) w.take(list); };
const add = (e) => { all.push(e); announce([e]); return e; };
const drop = (type, name) => { for (let i = all.length; i--; ) if (all[i].entryType === type && (name === undefined || all[i].name === String(name))) all.splice(i, 1); };
const markTime = (v, method) => {
  if (typeof v === 'number') { if (v < 0) throw new TypeError(`Failed to execute '${method}' on 'Performance': '${v}' cannot be a negative time stamp.`); return v; }
  const mark = all.findLast((m) => m.entryType === 'mark' && m.name === String(v)); if (mark) return mark.startTime;
  if (Object.hasOwn(times, v)) return times[v]; if (v === 'navigationStart') return 0;
  return faro.fail('SyntaxError', `Failed to execute '${method}' on 'Performance': The mark '${v}' does not exist.`);
};
mixin(Performance.prototype, {
  mark(name, o = {}) { return add(make(Mark, { name: String(name), entryType: 'mark', startTime: o.startTime === undefined ? faro.now() : markTime(+o.startTime, 'mark'), duration: 0, detail: o.detail === undefined ? null : structuredClone(o.detail) })); },
  measure(name, a, b) {
    const o = a !== null && typeof a === 'object' ? a : { start: a, end: b }, long = o.duration;
    const end = o.end !== undefined ? markTime(o.end, 'measure') : long !== undefined && o.start !== undefined ? markTime(o.start, 'measure') + long : faro.now();
    const start = o.start !== undefined ? markTime(o.start, 'measure') : long !== undefined ? end - long : 0;
    return add(make(Measure, { name: String(name), entryType: 'measure', startTime: start, duration: end - start, detail: o.detail === undefined ? null : structuredClone(o.detail) }));
  },
  clearMarks(n) { drop('mark', n); }, clearMeasures(n) { drop('measure', n); }, clearResourceTimings() {}, setResourceTimingBufferSize() {},
  getEntries() { return inOrder([...all]); }, getEntriesByName(n, t) { return inOrder(all.filter((e) => e.name === String(n) && (t === undefined || e.entryType === t))); }, getEntriesByType(t) { return inOrder(all.filter((e) => e.entryType === t)); },
});
const Timing = closed('PerformanceTiming', null, { toJSON() { const out = {}; for (const n of ['navigationStart', ...FETCHED.slice(1), ...LOADED]) out[n] = this[n]; return out; }, get navigationStart() { return Math.round(performance.timeOrigin); } });
for (const n in times) if (n !== 'workerStart') Object.defineProperty(Timing.prototype, n, { get: () => (times[n] || ['fetchStart', 'domainLookupStart', 'domainLookupEnd', 'connectStart', 'connectEnd'].includes(n) ? Math.round(performance.timeOrigin + times[n]) : 0), enumerable: true, configurable: true });
performance.timing = only(Timing);
const Old = closed('PerformanceNavigation', null, { get type() { return 0; }, get redirectCount() { return 0; }, toJSON() { return { type: 0, redirectCount: 0 }; } });
performance.navigation = only(Old);
const List = closed('PerformanceObserverEntryList', null, { getEntries() { return inOrder([...entryOf.get(this)]); }, getEntriesByType(t) { return this.getEntries().filter((e) => e.entryType === t); }, getEntriesByName(n, t) { return this.getEntries().filter((e) => e.name === String(n) && (t === undefined || e.entryType === t)); } });
class PerformanceObserver {
  #f; #types = new Set(); #found = []; #isDue = false; #mine = { take: (list) => this.#take(list) };
  constructor(f) { if (typeof f !== 'function') throw new TypeError("Failed to construct 'PerformanceObserver': parameter 1 is not of type 'Function'."); this.#f = f; }
  #take(list) {
    const mine = list.filter((e) => this.#types.has(e.entryType)); if (!mine.length) return;
    this.#found.push(...mine); if (this.#isDue) return; this.#isDue = true;
    faro.queueTask(() => { this.#isDue = false; const list = make(List, this.takeRecords()); if (list.getEntries().length) this.#f.call(this, list, this, {}); });
  }
  observe({ entryTypes, type, buffered } = {}) {
    if (!entryTypes && !type) throw new TypeError("Failed to execute 'observe' on 'PerformanceObserver': An observe() call must not include both entryTypes and type arguments.");
    for (const t of entryTypes ?? [type]) if (TYPES.includes(t)) this.#types.add(t);
    if (this.#types.size) watchers.add(this.#mine); if (buffered && type) this.#take(all.filter((e) => e.entryType === type && (e !== navigation || times.loadEventEnd)));
  }
  disconnect() { watchers.delete(this.#mine); this.#types.clear(); this.#found = []; } takeRecords() { return this.#found.splice(0); }
  static get supportedEntryTypes() { return Object.freeze([...TYPES]); }
}
expose(PerformanceObserver);

// ---------------------------------------------------------------------- navegador

const nav = G.navigator, status = (name, state) => { const s = only(Status); entryOf.set(s, { name, state }); return s; };
const Status = closed('PermissionStatus', EventTarget, { get name() { return entryOf.get(this).name; }, get state() { return entryOf.get(this).state; } });
faro.handlers(Status.prototype, ['change']);
const Permissions = closed('Permissions', null, { query(o) { return o?.name === undefined ? Promise.reject(new TypeError("Failed to execute 'query' on 'Permissions': Failed to read the 'name' property from 'PermissionDescriptor': Required member is undefined.")) : Promise.resolve(status(o.name, o.name === 'clipboard-write' ? 'granted' : 'denied')); } });
nav.permissions = only(Permissions);
if (nav.clipboard) nav.clipboard = only(closed('Clipboard', EventTarget), nav.clipboard);
if (nav.userActivation) dress(nav.userActivation, closed('UserActivation'));
const Plugins = closed('PluginArray', null, { length: 0, item: () => null, namedItem: () => null, refresh() {}, [Symbol.iterator]: Array.prototype[Symbol.iterator] }), Mimes = closed('MimeTypeArray', null, { length: 0, item: () => null, namedItem: () => null, [Symbol.iterator]: Array.prototype[Symbol.iterator] });
nav.plugins = only(Plugins); nav.mimeTypes = only(Mimes);
/** Nadie puede saber dónde está la persona: no hay a quién preguntar todavía. */
const GeoError = closed('GeolocationPositionError', null, { code: 1, message: 'User denied Geolocation', PERMISSION_DENIED: 1, POSITION_UNAVAILABLE: 2, TIMEOUT: 3 });
const refuse = (no) => { if (typeof no === 'function') faro.queueTask(() => no(only(GeoError))); };
const Geo = closed('Geolocation', null, { getCurrentPosition(ok, no) { refuse(no); }, watchPosition(ok, no) { refuse(no); return 1; }, clearWatch() {} });
nav.geolocation = only(Geo);
const Media = closed('MediaDevices', EventTarget, { enumerateDevices: () => Promise.resolve([]), getSupportedConstraints: () => ({}), getUserMedia: () => Promise.reject(new DOMException('Requested device not found', 'NotFoundError')), getDisplayMedia: () => Promise.reject(new DOMException('Permission denied', 'NotAllowedError')) });
faro.handlers(Media.prototype, ['devicechange']);
nav.mediaDevices = only(Media);
nav.getGamepads = () => [null, null, null, null];

/** `navigator.locks`, entre los que comparten este documento. */
const held = [], waiting = [];
const fits = (r) => !held.some((h) => h.name === r.name && (h.mode === 'exclusive' || r.mode === 'exclusive'));
const Lock = closed('Lock', null, { get name() { return entryOf.get(this).name; }, get mode() { return entryOf.get(this).mode; } });
const grant = (r) => {
  held.push(r); const lock = only(Lock); entryOf.set(lock, r);
  Promise.resolve().then(() => r.f(lock)).then(r.ok, r.no).finally(() => { const i = held.indexOf(r); if (i >= 0) held.splice(i, 1); next(); });
};
const next = () => { const blocked = new Set(); for (let i = 0; i < waiting.length; ) { const r = waiting[i]; if (!blocked.has(r.name) && fits(r)) { waiting.splice(i, 1); grant(r); } else { blocked.add(r.name); i++; } } };
const Locks = closed('LockManager', null, {
  request(name, o, f) {
    if (typeof o === 'function') [o, f] = [{}, o];
    return new Promise((ok, no) => {
      const { mode = 'exclusive', ifAvailable = false, steal = false, signal } = o ?? {}, r = { name: String(name), mode, f, ok, no };
      if (typeof f !== 'function') throw new TypeError("Failed to execute 'request' on 'LockManager': parameter 2 is not of type 'Function'.");
      if (r.name.startsWith('-')) faro.fail('NotSupportedError', "Failed to execute 'request' on 'LockManager': Names cannot start with '-'.");
      if (signal?.aborted) throw signal.reason;
      if (steal) for (let i = held.length; i--; ) if (held[i].name === r.name) held.splice(i, 1)[0].no(new DOMException('Lock broken by another request with the \'steal\' option.', 'AbortError'));
      if (ifAvailable && (!fits(r) || waiting.some((w) => w.name === r.name))) { Promise.resolve().then(() => f(null)).then(ok, no); return; }
      if (steal) return grant(r);
      waiting.push(r); signal?.addEventListener('abort', () => { const i = waiting.indexOf(r); if (i >= 0) { waiting.splice(i, 1); no(signal.reason); next(); } }, { once: true });
      next();
    });
  },
  query() { const show = (l) => l.map(({ name, mode }) => ({ name, mode, clientId: '' })); return Promise.resolve({ held: show(held), pending: show(waiting) }); },
});
nav.locks = only(Locks);

class Notification extends EventTarget {
  constructor(title) { super(); if (!arguments.length) throw new TypeError("Failed to construct 'Notification': 1 argument required, but only 0 present."); this.title = String(title); faro.queueTask(() => this.dispatchEvent(new Event('error'))); }
  close() {} static get permission() { return 'denied'; } static get maxActions() { return 2; } static requestPermission(f) { f?.('denied'); return Promise.resolve('denied'); }
}
faro.handlers(Notification.prototype, ['click', 'close', 'error', 'show']);
expose(Notification);

/** `cookieStore`, sobre las que ya ve la página. */
const jar = () => document.cookie.split('; ').filter(Boolean).map((c) => { const i = c.indexOf('='); return { name: i < 0 ? '' : c.slice(0, i), value: i < 0 ? c : c.slice(i + 1) }; });
const nameOf = (v) => (v !== null && typeof v === 'object' ? v.name : v === undefined ? undefined : String(v));
const Cookies = closed('CookieStore', EventTarget, {
  async getAll(v) { const n = nameOf(v); return jar().filter((c) => n === undefined || c.name === n); }, async get(v) { return (await this.getAll(v))[0] ?? null; },
  async set(a, b) {
    const { name, value, expires = null, domain = null, path = '/', sameSite = 'strict' } = a !== null && typeof a === 'object' ? a : { name: String(a), value: String(b) };
    if (/[;\x00-\x1f\x7f]/.test(name + value) || name.includes('=')) throw new TypeError("Failed to execute 'set' on 'CookieStore': Cookie name or value contains an invalid character.");
    document.cookie = `${name}=${value}; path=${path}; samesite=${sameSite}; secure${domain ? `; domain=${domain}` : ''}${expires === null ? '' : `; expires=${new Date(+expires).toUTCString()}`}`;
  },
  async delete(v) { const o = v !== null && typeof v === 'object' ? v : { name: String(v) }; await this.set({ ...o, value: '', expires: 0 }); },
});
faro.handlers(Cookies.prototype, ['change']);
G.cookieStore = only(Cookies);

// ---------------------------------------------------------------------- piezas sueltas

const { text: words, flag: mark } = faro.reflect;
Object.defineProperty(Text.prototype, 'assignedSlot', Object.getOwnPropertyDescriptor(Element.prototype, 'assignedSlot'));
faro.properties(Element.prototype, { part: { get() { return faro.tokens(this, 'part'); }, set(v) { this.setAttribute('part', v); } }, currentCSSZoom: { get() { return 1; } } });
faro.properties(HTMLInputElement.prototype, { align: words('align'), useMap: words('usemap'), webkitdirectory: mark('webkitdirectory'), incremental: mark('incremental'), webkitEntries: { get() { return []; } } });
for (const n of ['popoverTargetElement', 'popoverTargetAction']) Object.defineProperty(HTMLInputElement.prototype, n, Object.getOwnPropertyDescriptor(HTMLButtonElement.prototype, n));
for (const [n, i] of [['width', 2], ['height', 3]]) faro.properties(HTMLInputElement.prototype, { [n]: { get() { return this.type === 'image' ? Math.round(faro.rect(this)[i]) : 0; }, set(v) { this.setAttribute(n, Math.trunc(v) || 0); } } });
class QuotaExceededError extends DOMException { #quota; #requested; constructor(message = '', { quota, requested } = {}) { super(message, 'QuotaExceededError'); this.#quota = quota ?? null; this.#requested = requested ?? null; } get quota() { return this.#quota; } get requested() { return this.#requested; } }
expose(QuotaExceededError);
/** Cuándo se vio algo por primera vez. */
const Painted = entryClass('PerformancePaintTiming');
if (!faro.isWorker()) document.addEventListener('DOMContentLoaded', () => faro.requestFrame(() => faro.queueTask(() => { const startTime = faro.now(); for (const name of ['first-paint', 'first-contentful-paint']) add(make(Painted, { name, entryType: 'paint', startTime, duration: 0 })); })));
