// Clases que las páginas dan por hechas aunque casi nunca las usen: muchas librerías las miran o las amplían nada más empezar, y sin ellas no arrancan.
const G = globalThis, { expose, mixin, event } = faro, { closed, dataClass } = faro, forbidden = (name) => { throw new TypeError(`Failed to construct '${name}': Illegal constructor`); };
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
node('HTMLDirectoryElement', HTMLElement);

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
const corners = (quad) => { const list = []; for (let i = 0; i < 4; i++) list[i] = faro.need(quad, 'DOMQuad', i); return list; };
class DOMQuad {
  constructor(...p) { faro.extend(this, 'DOMQuad', [0, 1, 2, 3].map((i) => DOMPoint.fromPoint(p[i]))); }
  static { faro.fields(this.prototype, 'DOMQuad', ['p1', 'p2', 'p3', 'p4']); }
  static fromRect({ x = 0, y = 0, width: w = 0, height: h = 0 } = {}) { return new DOMQuad({ x, y }, { x: x + w, y }, { x: x + w, y: y + h }, { x, y: y + h }); }
  static fromQuad(q = {}) { return new DOMQuad(q.p1, q.p2, q.p3, q.p4); }
  getBounds() { const all = corners(this), xs = all.map((p) => p.x), ys = all.map((p) => p.y), x = Math.min(...xs), y = Math.min(...ys); return new DOMRect(x, y, Math.max(...xs) - x, Math.max(...ys) - y); }
  toJSON() { const [p1, p2, p3, p4] = corners(this); return { p1, p2, p3, p4 }; }
}
expose(DOMQuad);
faro.shapes.DOMQuad = DOMQuad.prototype;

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
  const c = { [`Trusted${name}`]: class {
    constructor(key, text) { if (key !== kinds) forbidden(`Trusted${name}`); faro.store(this, `Trusted${name}`, text); }
    toString() { return faro.need(this, `Trusted${name}`); } toJSON() { return faro.need(this, `Trusted${name}`); }
  } }[`Trusted${name}`];
  kinds[name] = [c, (v) => faro.peek(v, `Trusted${name}`) !== undefined]; expose(c);
}
class TrustedTypePolicy {
  #name; #rules;
  constructor(key, name, rules) { if (key !== kinds) forbidden('TrustedTypePolicy'); this.#name = name; this.#rules = rules; }
  get name() { return this.#name; }
  #make(kind, args) {
    const rule = this.#rules[`create${kind}`];
    if (typeof rule !== 'function') throw new TypeError(`Failed to execute 'create${kind}' on 'TrustedTypePolicy': Policy ${this.#name}'s TrustedTypePolicyOptions did not specify a 'create${kind}' member.`);
    const made = rule(...args); return new kinds[kind][0](kinds, made == null ? '' : String(made));
  }
  createHTML(...a) { return this.#make('HTML', a); } createScript(...a) { return this.#make('Script', a); } createScriptURL(...a) { return this.#make('ScriptURL', a); }
}
class TrustedTypePolicyFactory {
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
  #types; #shown;
  constructor(key, types, shown) { if (key !== kinds) forbidden('ViewTransition'); this.#types = new faro.real.Set(types); this.#shown = shown; }
  get finished() { return this.#shown; } get ready() { return this.#shown; } get updateCallbackDone() { return this.#shown; } get types() { return this.#types; } skipTransition() {}
}
expose(ViewTransition);
Document.prototype.startViewTransition = function (how) {
  const update = typeof how === 'function' ? how : how?.update;
  const done = new Promise((ok) => faro.requestFrame(() => ok())).then(() => update?.());
  const shown = done.then(() => {});
  shown.catch(() => {});
  return new ViewTransition(kinds, how?.types ?? [], shown);
};

// ---------------------------------------------------------------------- medidas de la carga

/** Siempre la misma: no hay navegaciones que no cambien de documento y se cuenten aparte. */
const NAVIGATION_ID = 1;
const Entry = dataClass('PerformanceEntry', ['name', 'entryType', 'startTime', 'duration', 'navigationId'], null, {
  toJSON() { const { name, entryType, startTime, duration, navigationId } = this; return { name, entryType, startTime, duration, navigationId }; },
});
const Measure = dataClass('PerformanceMeasure', ['detail'], Entry), Painted = dataClass('PerformancePaintTiming', ['paintTime', 'presentationTime'], Entry);
const entry = (kind, name, entryType, startTime, duration, ...more) => faro.record(kind.prototype, kind.brand, String(name), entryType, startTime, duration, NAVIGATION_ID, ...more);
const FETCHED = ['workerStart', 'redirectStart', 'redirectEnd', 'fetchStart', 'domainLookupStart', 'domainLookupEnd', 'connectStart', 'connectEnd', 'secureConnectionStart', 'requestStart', 'responseStart', 'responseEnd'];
const LOADED = ['unloadEventStart', 'unloadEventEnd', 'domInteractive', 'domContentLoadedEventStart', 'domContentLoadedEventEnd', 'domComplete', 'loadEventStart', 'loadEventEnd'];
/** Las de una descarga llevan todo lo suyo junto: la de la propia página se va llenando mientras carga. */
const together = (name, names, Base) => {
  const c = dataClass(name, names.map((n) => [n, (own) => own[n], 0]), Base, {
    toJSON() { const out = Reflect.apply(Base.prototype.toJSON, this, []); for (const n of names) out[n] = this[n]; return out; },
  });
  // Lo mismo sirve para la que hereda de ella.
  return { ...c, count: c.count - 1 };
};
const Resource = together('PerformanceResourceTiming', ['initiatorType', 'nextHopProtocol', 'deliveryType', ...FETCHED, 'transferSize', 'encodedBodySize', 'decodedBodySize', 'serverTiming', 'renderBlockingStatus', 'responseStatus', 'contentType', 'contentEncoding', 'finalResponseHeadersStart', 'firstInterimResponseStart'], Entry);
const Navigation = together('PerformanceNavigationTiming', [...LOADED, 'type', 'redirectCount', 'activationStart'], Resource);
const times = Object.fromEntries([...FETCHED, ...LOADED].map((n) => [n, 0]));
const own = {
  ...times, initiatorType: 'navigation', nextHopProtocol: '', deliveryType: '', transferSize: 0, encodedBodySize: 0, decodedBodySize: 0, serverTiming: [], renderBlockingStatus: 'non-blocking', responseStatus: 200,
  get contentType() { return document.contentType; }, contentEncoding: '', get finalResponseHeadersStart() { return own.responseStart; }, firstInterimResponseStart: 0, type: 'navigate', redirectCount: 0, activationStart: 0,
};
const navigation = entry(Navigation, '', 'navigation', 0, 0, own), all = [navigation], watchers = new Set();
const stamp = (...names) => { const now = faro.now(); for (let i = 0; i < names.length; i++) if (!own[names[i]]) own[names[i]] = now; if (own.loadEventEnd) faro.change(navigation, 'PerformanceEntry', 3, own.loadEventEnd); };
faro.start(() => { faro.change(navigation, 'PerformanceEntry', 0, faro.pageUrl()); for (const n of ['responseStart', 'responseEnd', 'requestStart']) own[n] = 0; stamp('responseStart', 'responseEnd', 'requestStart'); });
if (!faro.isWorker()) {
  document.addEventListener('readystatechange', () => { if (document.readyState === 'interactive') stamp('domInteractive', 'domContentLoadedEventStart'); if (document.readyState === 'complete') stamp('domComplete', 'loadEventStart'); });
  G.addEventListener('DOMContentLoaded', () => stamp('domContentLoadedEventEnd'));
  G.addEventListener('load', () => faro.queueTask(() => { stamp('loadEventEnd'); announce(navigation); }));
}
const TYPES = ['mark', 'measure', 'navigation', 'paint'];
const sort = Function.prototype.call.bind(Array.prototype.sort), startOf = (e) => faro.need(e, 'PerformanceEntry', 2);
/** Las que cumplen algo, por orden y en una lista para la página. */
const inOrder = (list, fits) => { const out = []; for (let i = 0; i < list.length; i++) if (!fits || fits(list[i])) out[out.length] = list[i]; return sort(out, (a, b) => startOf(a) - startOf(b)); };
const named = (n, t) => (e) => e.name === String(n) && (t === undefined || e.entryType === String(t)), typed = (t) => (e) => e.entryType === String(t);
const announce = (e) => watchers.forEach((w) => w.take(e));
const add = (e) => { all[all.length] = e; announce(e); return e; };
const drop = (type, name) => { for (let i = all.length; i--; ) if (all[i].entryType === type && (name === undefined || all[i].name === String(name))) all.splice(i, 1); };
const markTime = (v, method) => {
  if (typeof v === 'number') { if (v < 0) throw new TypeError(`Failed to execute '${method}' on 'Performance': '${v}' cannot be a negative time stamp.`); return v; }
  const mark = all.findLast((m) => m.entryType === 'mark' && m.name === String(v)); if (mark) return mark.startTime;
  if (Object.hasOwn(times, v)) return own[v]; if (v === 'navigationStart') return 0;
  return faro.fail('SyntaxError', `Failed to execute '${method}' on 'Performance': The mark '${v}' does not exist.`);
};
const newMark = (name, { startTime, detail }, what) => {
  name = String(name);
  if (Object.hasOwn(times, name) || name === 'navigationStart') faro.fail('SyntaxError', `Failed to ${what}: '${name}' is part of the PerformanceTiming interface, and cannot be used as a mark name.`);
  if (startTime !== undefined && +startTime < 0) throw new TypeError(`Failed to ${what}: '${name}' cannot have a negative start time.`);
  return entry(Mark, name, 'mark', startTime === undefined ? faro.now() : +startTime, 0, detail === undefined ? null : structuredClone(detail));
};
// La única que puede crear la página.
class PerformanceMark extends Entry.class {
  constructor(name, o = {}) {
    if (!arguments.length) throw new TypeError("Failed to construct 'PerformanceMark': 1 argument required, but only 0 present.");
    return Object.setPrototypeOf(newMark(name, o ?? {}, "construct 'PerformanceMark'"), new.target.prototype);
  }
  static { delete this.prototype.constructor; faro.fields(this.prototype, 'PerformanceMark', ['detail'], Entry.count); Object.defineProperty(this.prototype, 'constructor', { value: this, writable: true, configurable: true }); }
}
expose(PerformanceMark);
const Mark = { prototype: PerformanceMark.prototype, brand: 'PerformanceMark PerformanceEntry' };
mixin(Performance.prototype, {
  mark(name, o = {}) { return add(newMark(name, o ?? {}, "execute 'mark' on 'Performance'")); },
  measure(name, a, b) {
    const o = a !== null && typeof a === 'object' ? a : { start: a, end: b }, long = o.duration;
    const end = o.end !== undefined ? markTime(o.end, 'measure') : long !== undefined && o.start !== undefined ? markTime(o.start, 'measure') + long : faro.now();
    const start = o.start !== undefined ? markTime(o.start, 'measure') : long !== undefined ? end - long : 0;
    return add(entry(Measure, name, 'measure', start, end - start, o.detail === undefined ? null : structuredClone(o.detail)));
  },
  clearMarks(n) { drop('mark', n); }, clearMeasures(n) { drop('measure', n); }, clearResourceTimings() {}, setResourceTimingBufferSize() {},
  getEntries() { return inOrder(all); }, getEntriesByName(n, t) { return inOrder(all, named(n, t)); }, getEntriesByType(t) { return inOrder(all, typed(t)); },
});
const Timing = closed('PerformanceTiming', null, { toJSON() { const out = {}; for (const n of ['navigationStart', ...FETCHED.slice(1), 'domLoading', ...LOADED]) out[n] = this[n]; return out; }, get navigationStart() { faro.need(this, 'PerformanceTiming'); return Math.round(performance.timeOrigin); } });
for (const n in times) if (n !== 'workerStart') Object.defineProperty(Timing.prototype, n, { get() { faro.need(this, 'PerformanceTiming'); return own[n] || ['fetchStart', 'domainLookupStart', 'domainLookupEnd', 'connectStart', 'connectEnd'].includes(n) ? Math.round(performance.timeOrigin + own[n]) : 0; }, enumerable: true, configurable: true });
// Se empieza a leer en cuanto llega la respuesta.
faro.properties(Timing.prototype, { domLoading: { get() { faro.need(this, 'PerformanceTiming'); return Math.round(performance.timeOrigin + own.responseStart); } } });
const Old = closed('PerformanceNavigation', null, { get type() { return faro.need(this, 'PerformanceNavigation') && 0; }, get redirectCount() { return faro.need(this, 'PerformanceNavigation') && 0; }, toJSON() { return { type: 0, redirectCount: 0 }; } });
faro.constants(Old, { TYPE_NAVIGATE: 0, TYPE_RELOAD: 1, TYPE_BACK_FORWARD: 2, TYPE_RESERVED: 255 });
faro.endow(performance, 'Performance', { timing: faro.record(Timing.prototype, 'PerformanceTiming', true), navigation: faro.record(Old.prototype, 'PerformanceNavigation', true) });
const List = closed('PerformanceObserverEntryList', null, {
  getEntries() { return inOrder(faro.need(this, 'PerformanceObserverEntryList')); }, getEntriesByType(t) { return inOrder(faro.need(this, 'PerformanceObserverEntryList'), typed(t)); },
  getEntriesByName(n, t) { return inOrder(faro.need(this, 'PerformanceObserverEntryList'), named(n, t)); },
});
class PerformanceObserver {
  #f; #types = new Set(); #found = []; #isDue = false; #mine = { take: (e) => this.#take(e) };
  constructor(f) { if (typeof f !== 'function') throw new TypeError("Failed to construct 'PerformanceObserver': parameter 1 is not of type 'Function'."); this.#f = f; }
  #take(e) {
    if (!this.#types.has(faro.need(e, 'PerformanceEntry', 1))) return;
    this.#found[this.#found.length] = e; if (this.#isDue) return; this.#isDue = true;
    faro.queueTask(() => { this.#isDue = false; const list = this.#found; this.#found = []; if (list.length) Reflect.apply(this.#f, this, [faro.record(List.prototype, 'PerformanceObserverEntryList', list), this, {}]); });
  }
  observe({ entryTypes, type, buffered } = {}) {
    if (!entryTypes && !type) throw new TypeError("Failed to execute 'observe' on 'PerformanceObserver': An observe() call must not include both entryTypes and type arguments.");
    for (const t of entryTypes ?? [type]) if (TYPES.includes(t)) this.#types.add(t);
    if (this.#types.size) watchers.add(this.#mine); if (buffered && type) for (const e of all) if (e.entryType === type && (e !== navigation || own.loadEventEnd)) this.#take(e);
  }
  disconnect() { watchers.delete(this.#mine); this.#types.clear(); this.#found = []; } takeRecords() { const list = this.#found; this.#found = []; return list; }
  static get supportedEntryTypes() { return Object.freeze([...TYPES]); }
}
expose(PerformanceObserver);

// ---------------------------------------------------------------------- navegador

const status = (name, state) => faro.target(Status.prototype, 'PermissionStatus', name, state);
const Status = closed('PermissionStatus', EventTarget);
faro.fields(Status.prototype, 'PermissionStatus', ['name', 'state']); faro.handlers(Status.prototype, ['change']);
const Permissions = closed('Permissions', null, { query(o) { return o?.name === undefined ? Promise.reject(new TypeError("Failed to execute 'query' on 'Permissions': Failed to read the 'name' property from 'PermissionDescriptor': Required member is undefined.")) : Promise.resolve(status(o.name, o.name === 'clipboard-write' ? 'granted' : 'denied')); } });
const listPlugins = faro.listing('PluginArray', { namedItem(name) { return null; }, refresh() {} }), listMimes = faro.listing('MimeTypeArray', { namedItem(name) { return null; } });
/** Nadie puede saber dónde está la persona: no hay a quién preguntar todavía. */
const Lost = dataClass('GeolocationPositionError', ['code', 'message']);
faro.constants(Lost.class, { PERMISSION_DENIED: 1, POSITION_UNAVAILABLE: 2, TIMEOUT: 3 });
const refuse = (no) => { if (typeof no === 'function') faro.queueTask(() => no(faro.record(Lost.prototype, Lost.brand, 1, 'User denied Geolocation'))); };
const Geo = closed('Geolocation', null, { getCurrentPosition(ok, no) { refuse(no); }, watchPosition(ok, no) { refuse(no); return 1; }, clearWatch() {} });
const Media = closed('MediaDevices', EventTarget, { enumerateDevices: () => Promise.resolve([]), getSupportedConstraints: () => ({}), getUserMedia: () => Promise.reject(new DOMException('Requested device not found', 'NotFoundError')), getDisplayMedia: () => Promise.reject(new DOMException('Permission denied', 'NotAllowedError')) });
faro.handlers(Media.prototype, ['devicechange']);
mixin(Navigator.prototype, { getGamepads() { return [null, null, null, null]; } });

/** `navigator.locks`. Quién tiene cada cerrojo se apunta fuera: los comparten los marcos y los `Worker` de la pestaña que sean del mismo origen. */
const requests = new Map(), Lock = dataClass('Lock', ['name', 'mode']);
let client = '';
const clientId = () => (client ||= Array.from(faro.random(16), (c) => c.charCodeAt(0).toString(16).padStart(2, '0')).join('').toUpperCase());
/** Llama a quien lo pidió. Se suelta antes de contar cómo ha ido. */
const run = (r, lock, id) => { const end = (tell) => (x) => { if (requests.delete(id)) faro.dropLock(id); tell(x); }; faro.then(faro.then(Promise.resolve(), () => r.work(lock)), end(r.ok), end(r.no)); };
const grant = (id, r) => { r.stop?.(); run(r, faro.record(Lock.prototype, Lock.brand, r.name, r.mode), id); };
faro.hook('lockChanged', (id, isHeld) => {
  const r = requests.get(id);
  if (!r) return;
  if (isHeld) { grant(id, r); return; }
  requests.delete(id); r.no(new DOMException("Lock broken by another request with the 'steal' option.", 'AbortError'));
});
const check = (x, what) => { if (!faro.peek(x, 'LockManager')) throw new TypeError(`${what}Illegal invocation`); };
const Locks = closed('LockManager', null, {
  request(name, options, work) {
    const what = "Failed to execute 'request' on 'LockManager': ", given = arguments.length;
    return new Promise((ok, no) => {
      check(this, what);
      if (given < 2) throw new TypeError(`${what}2 arguments required, but only ${given} present.`);
      if (given === 2) [options, work] = [undefined, options];
      name = String(name);
      const { ifAvailable = false, mode = 'exclusive', signal, steal = false } = options ?? {}, r = { name, mode: String(mode), work, ok, no, stop: null };
      const wrong = (text) => faro.fail('NotSupportedError', what + text);
      if (r.mode !== 'exclusive' && r.mode !== 'shared') throw new TypeError(`${what}Failed to read the 'mode' property from 'LockOptions': The provided value '${r.mode}' is not a valid enum value of type LockMode.`);
      if (signal !== undefined && !faro.signalOf(signal)) throw new TypeError(`${what}Failed to read the 'signal' property from 'LockOptions': Failed to convert value to 'AbortSignal'.`);
      if (typeof work !== 'function') throw new TypeError(`${what}parameter ${given === 2 ? 2 : 3} is not of type 'Function'.`);
      if (name[0] === '-') wrong("Names cannot start with '-'.");
      if (steal && ifAvailable) wrong("The 'steal' and 'ifAvailable' options cannot be used together.");
      if (steal && r.mode !== 'exclusive') wrong("The 'steal' option may only be used with 'exclusive' locks.");
      if (signal && steal) wrong("The 'signal' and 'steal' options cannot be used together.");
      if (signal && ifAvailable) wrong("The 'signal' and 'ifAvailable' options cannot be used together.");
      if (signal?.aborted) throw signal.reason;
      const { 0: id, 1: isHeld } = faro.askLock(name, r.mode === 'shared', !!ifAvailable, !!steal, clientId());
      if (!id) { run(r, null, 0); return; }
      requests.set(id, r);
      if (isHeld) { grant(id, r); return; }
      if (signal) r.stop = faro.onAbort(signal, () => { if (requests.delete(id)) { faro.dropLock(id); no(signal.reason); } });
    });
  },
  query() {
    try { check(this, "Failed to execute 'query' on 'LockManager': "); } catch (e) { return Promise.reject(e); }
    const show = (flat) => { const out = []; for (let i = 0; i < flat.length; i += 3) out[out.length] = { clientId: flat[i + 2], mode: flat[i + 1] ? 'shared' : 'exclusive', name: flat[i] }; return out; };
    const { 0: held, 1: pending } = faro.locks();
    return Promise.resolve({ held: show(held), pending: show(pending) });
  },
});
faro.endow(G.navigator, 'Navigator', { permissions: only(Permissions), plugins: listPlugins([]), mimeTypes: listMimes([]), geolocation: only(Geo), mediaDevices: only(Media), locks: faro.record(Locks.prototype, 'LockManager', true) });

class Notification extends EventTarget {
  #title;
  constructor(title) { super(); if (!arguments.length) throw new TypeError("Failed to construct 'Notification': 1 argument required, but only 0 present."); this.#title = String(title); faro.queueTask(() => this.dispatchEvent(new Event('error'))); }
  get title() { return this.#title; } close() {} static get permission() { return 'denied'; } static get maxActions() { return 2; } static requestPermission(f) { f?.('denied'); return Promise.resolve('denied'); }
}
faro.handlers(Notification.prototype, ['click', 'close', 'error', 'show']);
expose(Notification);

/** `cookieStore`, sobre las que ya ve la página. */
const split = (c) => { const i = c.indexOf('='); return { name: i < 0 ? '' : c.slice(0, i), value: i < 0 ? c : c.slice(i + 1) }; };
const jar = () => document.cookie.split('; ').filter(Boolean).map(split);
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
const cookieList = (v) => Object.freeze([...v]);
event('CookieChangeEvent', Event, { changed: cookieList([]), deleted: cookieList([]) }, { changed: cookieList, deleted: cookieList });
/** Avisa de lo que cambia la propia página, por `cookieStore` o por `document.cookie`. */
const writeCookie = faro.setCookie;
faro.setCookie = (text) => {
  const before = faro.cookies();
  writeCookie(text);
  if (faro.cookies() === before) return;
  const old = new Map(before.split('; ').filter(Boolean).map(split).map((c) => [c.name, c.value])), now = jar();
  const changed = now.filter((c) => old.get(c.name) !== c.value), names = new Set(now.map((c) => c.name));
  const deleted = [...old.keys()].filter((name) => !names.has(name)).map((name) => ({ name, value: undefined }));
  faro.queueTask(() => faro.fire(G.cookieStore, 'change', G.CookieChangeEvent, { changed, deleted }));
};

// ---------------------------------------------------------------------- piezas sueltas

const { text: words, flag: mark } = faro.reflect;
Object.defineProperty(Text.prototype, 'assignedSlot', Object.getOwnPropertyDescriptor(Element.prototype, 'assignedSlot'));
faro.properties(Element.prototype, { part: { get() { return faro.tokens(this, 'part'); }, set(v) { this.setAttribute('part', v); } }, currentCSSZoom: { get() { return faro.zoomOf(this); } } });
faro.properties(HTMLInputElement.prototype, { align: words('align'), useMap: words('usemap'), webkitdirectory: mark('webkitdirectory'), incremental: mark('incremental'), webkitEntries: { get() { return []; } } });
for (const n of ['popoverTargetElement', 'popoverTargetAction']) Object.defineProperty(HTMLInputElement.prototype, n, Object.getOwnPropertyDescriptor(HTMLButtonElement.prototype, n));
for (const [n, i] of [['width', 2], ['height', 3]]) faro.properties(HTMLInputElement.prototype, { [n]: { get() { return this.type === 'image' ? Math.round(faro.rect(this)[i] / faro.zoomOf(this)) : 0; }, set(v) { this.setAttribute(n, Math.trunc(v) || 0); } } });
class QuotaExceededError extends DOMException { #quota; #requested; constructor(message = '', { quota, requested } = {}) { super(message, 'QuotaExceededError'); this.#quota = quota ?? null; this.#requested = requested ?? null; } get quota() { return this.#quota; } get requested() { return this.#requested; } }
expose(QuotaExceededError);
/** Cuándo se vio algo por primera vez. */
if (!faro.isWorker()) document.addEventListener('DOMContentLoaded', () => faro.requestFrame(() => faro.queueTask(() => { const startTime = faro.now(); for (const name of ['first-paint', 'first-contentful-paint']) add(entry(Painted, name, 'paint', startTime, 0, startTime, startTime)); })));
