// `window`: el tiempo, la dirección, el historial, el almacenamiento y lo que queda.
const G = globalThis, { expose, fire } = faro;

// Lo que la página conoce como su ventana. En un marco no es el objeto global, sino uno que hay delante y que no cambia al ir a otro documento.
const [ownFrame, parentFrame] = faro.ownFrame(), self = () => faro.frameWindow(ownFrame);
const windows = { window: self, self, frames: self, parent: () => (faro.isClosed() ? null : faro.frameWindow(parentFrame)), top: () => (faro.isClosed() ? null : faro.frameWindow(0)) };
for (const name in windows) Object.defineProperty(G, name, { get: windows[name], set(v) { if (name !== 'window' && name !== 'top') Object.defineProperty(G, name, { value: v, writable: true, configurable: true, enumerable: true }); }, enumerable: true, configurable: true });
faro.mixin(G, { get name() { return faro.frameName(); }, set name(v) { faro.setFrameName(String(v)); }, get closed() { return faro.isClosed(); }, get length() { return faro.childCount(); }, set length(v) { Object.defineProperty(G, 'length', { value: v, writable: true, configurable: true, enumerable: true }); }, get frameElement() { return faro.frameElement(); }, get origin() { return faro.origin(); } });
Object.assign(G, { status: '', opener: null, isSecureContext: faro.isSecure(), crossOriginIsolated: false, external: {}, event: undefined });
const Window = { Window: class extends EventTarget { constructor() { throw new TypeError('Illegal constructor'); } } }.Window;
expose(Window);
Object.setPrototypeOf(G, Window.prototype);
// Los marcos, por su número o por su nombre, y los elementos con `id` son variables globales, siempre que nadie más use ese nombre.
const named = (k) => {
  if (typeof k !== 'string' || !k) return null;
  const id = faro.childCount() ? faro.childNamed(k) : null, found = id === null ? faro.named(k) : null;
  return id !== null ? faro.frameWindow(id) : Array.isArray(found) ? Object.setPrototypeOf(found, HTMLCollection.prototype) : found;
};
Object.setPrototypeOf(Window.prototype, new Proxy(EventTarget.prototype, {
  get: (t, k, r) => (k in t ? Reflect.get(t, k, r) : named(k) ?? undefined), has: (t, k) => k in t || !!named(k),
  getOwnPropertyDescriptor(t, k) { const own = Reflect.getOwnPropertyDescriptor(t, k); return own; },
}));

const live = (members) => faro.mixin(G, members);
live({
  get innerWidth() { return faro.viewport()[0]; }, get innerHeight() { return faro.viewport()[1]; }, get outerWidth() { return faro.viewport()[0]; }, get outerHeight() { return faro.viewport()[1]; }, get devicePixelRatio() { return faro.viewport()[2]; },
  get scrollX() { return faro.scrollOf(document)[0]; }, get scrollY() { return faro.scrollOf(document)[1]; }, get pageXOffset() { return G.scrollX; }, get pageYOffset() { return G.scrollY; },
  get screenX() { return 0; }, get screenY() { return 0; }, get screenLeft() { return 0; }, get screenTop() { return 0; }, ...faro.scrolling(() => document),
});
for (const n of ['scroll', 'scrollTo', 'scrollBy']) { const f = G[n]; G[n] = (...args) => f.apply(G, args); }
const bar = { visible: true };
Object.assign(G, { locationbar: bar, menubar: bar, personalbar: bar, scrollbars: bar, statusbar: bar, toolbar: bar });
G.screen = { get width() { return faro.viewport()[0]; }, get height() { return faro.viewport()[1]; }, get availWidth() { return faro.viewport()[0]; }, get availHeight() { return faro.viewport()[1]; }, availLeft: 0, availTop: 0, colorDepth: 24, pixelDepth: 24, orientation: { type: 'landscape-primary', angle: 0, addEventListener() {}, removeEventListener() {} } };
class VisualViewport extends EventTarget { get width() { return faro.viewport()[0]; } get height() { return faro.viewport()[1]; } get scale() { return 1; } get offsetLeft() { return 0; } get offsetTop() { return 0; } get pageLeft() { return G.scrollX; } get pageTop() { return G.scrollY; } }
faro.handlers(VisualViewport.prototype, ['resize', 'scroll']);
expose(VisualViewport);
G.visualViewport = new VisualViewport();

// ---------------------------------------------------------------------- tiempo

Object.assign(G, {
  setTimeout(f, ms = 0, ...args) { return faro.setTimer(f, +ms || 0, false, args); }, setInterval(f, ms = 0, ...args) { return faro.setTimer(f, +ms || 0, true, args); },
  clearTimeout(id) { faro.clearTimer(id); }, clearInterval(id) { faro.clearTimer(id); },
  requestAnimationFrame(f) { return faro.requestFrame(f); }, cancelAnimationFrame(id) { faro.cancelFrame(id); }, queueMicrotask(f) { faro.queueMicrotask(f); },
  requestIdleCallback(f, o) { return G.setTimeout(() => { const from = faro.now(); f({ didTimeout: false, timeRemaining: () => Math.max(0, 50 - (faro.now() - from)) }); }, 1); }, cancelIdleCallback(id) { faro.clearTimer(id); },
  reportError(e) { faro.report(e); },
});
const marks = [];
class Performance extends EventTarget {
  now() { return faro.now(); } get timeOrigin() { return origin; } toJSON() { return { timeOrigin: origin }; }
  mark(name, o) { const e = { name, entryType: 'mark', startTime: o?.startTime ?? faro.now(), duration: 0, detail: o?.detail ?? null }; marks.push(e); return e; }
  measure(name, a, b) { const at = (v, other) => (typeof v === 'number' ? v : marks.findLast((m) => m.name === v)?.startTime ?? other), o = typeof a === 'object' && a ? a : { start: a, end: b }, from = at(o.start, 0), to = at(o.end, faro.now()); const e = { name, entryType: 'measure', startTime: from, duration: to - from, detail: o.detail ?? null }; marks.push(e); return e; }
  clearMarks(n) { for (let i = marks.length; i--; ) if (marks[i].entryType === 'mark' && (n === undefined || marks[i].name === n)) marks.splice(i, 1); } clearMeasures(n) { for (let i = marks.length; i--; ) if (marks[i].entryType === 'measure' && (n === undefined || marks[i].name === n)) marks.splice(i, 1); }
  getEntries() { return [...marks]; } getEntriesByName(n) { return marks.filter((m) => m.name === n); } getEntriesByType(t) { return marks.filter((m) => m.entryType === t); }
}
const origin = typeof Date === 'function' ? Date.now() : 0;
expose(Performance);
G.performance = new Performance();
G.performance.timing = { navigationStart: origin }; G.performance.navigation = { type: 0 };
class PerformanceObserver { constructor(f) {} observe() {} disconnect() {} takeRecords() { return []; } static get supportedEntryTypes() { return []; } }
expose(PerformanceObserver);

// ---------------------------------------------------------------------- dirección e historial

const go = (url, replaces = false) => {
  const now = faro.pageUrl(), to = faro.url(String(url), faro.baseUrl())?.[0];
  if (!to) faro.fail('SyntaxError', `Failed to set the 'href' property on 'Location': '${url}' is not a valid URL.`);
  if (to.startsWith('javascript:')) { faro.evaluate(decodeURIComponent(to.slice(11))); return; }
  if (to.includes('#') && to.split('#')[0] === now.split('#')[0]) { jump(to, now, replaces); return; }
  faro.navigate(to, null, null, '', null, replaces);
};
/** Va a otro punto de la misma página. */
const jump = (to, now, replaces = false) => {
  if (to !== now) { if (replaces) entries[at] = [to, null]; else { entries.splice(at + 1); entries.push([to, null]); at++; faro.pushStep(); } faro.setPageUrl(to); }
  reach();
  if (to !== now) faro.queueTask(() => { fire(G, 'popstate', PopStateEvent, { state: entries[at][1] }); fire(G, 'hashchange', HashChangeEvent, { oldURL: now, newURL: to }); });
};
let marked = null;
const reach = () => {
  const id = decodeURIComponent(location.hash.slice(1)), e = id ? document.getElementById(id) ?? document.querySelector(`a[name="${CSS.escape(id)}"]`) : null;
  if (marked) faro.setState(marked, 'target', false);
  marked = e;
  if (e) { faro.setState(e, 'target', true); e.scrollIntoView(); } else if (!id || id.toLowerCase() === 'top') G.scrollTo(0, 0);
};
class Location {}
const location = new Location();
for (const [i, name] of ['href', 'origin', 'protocol', 'username', 'password', 'host', 'hostname', 'port', 'pathname', 'search', 'hash'].entries()) {
  if (name === 'username' || name === 'password') continue;
  Object.defineProperty(location, name, { enumerable: true, get: () => faro.url(faro.pageUrl())[i], set: name === 'origin' ? undefined : (v) => go(name === 'href' ? v : faro.changeUrl(faro.pageUrl(), name, String(v))[0]) });
}
faro.mixin(location, { assign(v) { go(v); }, replace(v) { go(v, true); }, reload() { faro.navigate(faro.pageUrl(), null, null, '', null, true); }, toString() { return this.href; } });
for (const n of ['assign', 'replace', 'reload', 'toString']) Object.defineProperty(location, n, { enumerable: false });
location.ancestorOrigins = [];
expose(Location);
Object.defineProperty(G, 'location', { get: () => location, set: (v) => go(v), enumerable: true, configurable: faro.isWorker() });
const entries = [[faro.pageUrl(), null]];
let at = 0;
const kept = faro.isWorker() ? null : faro.keptSteps();
if (kept) {
  const list = kept[1]; at = kept[0]; entries.length = 0;
  for (let i = 0; i < list.length; i += 2) entries.push([list[i], list[i + 1] && faro.unpack([[], list[i + 1]])[0]]);
}
/** La página se va a soltar: hay que recordar por dónde ha pasado. */
faro.hook('keepSteps', () => faro.keepSteps(at, entries.flatMap(([url, state]) => [url, state === null ? null : faro.pack(state, "'pushState' on 'History'")[1]])));
// Hay páginas que usan las funciones de `history` de un `<iframe>` con el suyo: manda el objeto, no de dónde sale la función.
const put = Symbol.for('faro.put');
class History {
  get length() { return faro.steps() + 1; } get state() { return entries[at][1]; } scrollRestoration = 'auto';
  [put](state, url, isNew) {
    const to = url == null ? faro.pageUrl() : faro.url(String(url), faro.baseUrl())?.[0], a = to && faro.url(to), b = faro.url(faro.pageUrl());
    if (!to || a[1] !== b[1] || (b[1] === 'null' && a[8] !== b[8])) faro.fail('SecurityError', `Failed to execute '${isNew ? 'pushState' : 'replaceState'}' on 'History': A history state object with URL '${url}' cannot be created in a document with origin '${b[1]}' and URL '${b[0]}'.`);
    const entry = [to, structuredClone(state)];
    if (isNew) { entries.splice(at + 1); entries.push(entry); at++; faro.pushStep(); } else entries[at] = entry;
    faro.setPageUrl(to);
  }
  pushState(state, _, url) { this[put](state, url, true); } replaceState(state, _, url) { this[put](state, url, false); }
  go(n = 0) {
    if (!n) { G.location.reload(); return; }
    faro.stride(Math.trunc(n) || 0);
  }
  back() { this.go(-1); } forward() { this.go(1); }
}
expose(History);
/** Avanza o retrocede un sitio dentro de este documento. */
faro.hook('step', (n) => {
  if (!entries[at + n]) return;
  const now = faro.pageUrl(); at += n; const [to, state] = entries[at]; faro.setPageUrl(to);
  fire(G, 'popstate', PopStateEvent, { state });
  if (to !== now && to.split('#')[0] === now.split('#')[0]) { reach(); fire(G, 'hashchange', HashChangeEvent, { oldURL: now, newURL: to }); }
});
faro.hook('jump', (to, replaces) => jump(to, faro.pageUrl(), replaces));
Object.defineProperty(G, 'history', { value: new History(), enumerable: true, configurable: true });
/** Sigue un enlace. */
faro.follow = (a, event) => {
  const href = a.getAttribute('href') ?? a.getAttribute('xlink:href');
  if (href === null) return;
  const to = faro.url(href.trim(), faro.baseUrl())?.[0];
  if (!to) return;
  const isApart = !!event && (event.metaKey || event.ctrlKey || event.button === 1), where = faro.targetOf(a);
  if (a.hasAttribute('download')) faro.navigate(to, null, null, false, a.getAttribute('download'));
  else if (isApart) faro.navigate(to, null, null, '_blank');
  else if (where && where.toLowerCase() !== '_self') { if (!to.startsWith('javascript:')) faro.navigate(to, null, null, where); } else go(to);
};
/** Dónde hay que abrir un enlace o un formulario: lo que diga él o, si no, el primer `<base target>`. */
faro.targetOf = (e, own = e.getAttribute('target')) => (own ?? document.querySelector('base[target]')?.getAttribute('target') ?? '').trim();
Object.assign(G, { open(url, name) { const to = url && faro.url(String(url), faro.baseUrl())?.[0], id = to ? faro.navigate(to, null, null, name === undefined || name === '' ? '_blank' : String(name)) : null; return id === null || id === undefined ? null : faro.frameWindow(id); }, close() {}, stop() {}, focus() { faro.focusFrame(ownFrame); }, blur() {}, print() {}, alert(m = '') { if (!faro.forbids('modals')) faro.dialog?.('alert', String(m)) ?? faro.log('warn', `[aviso] ${m}`); }, confirm(m = '') { return !faro.forbids('modals') && (faro.dialog?.('confirm', String(m)) ?? false); }, prompt(m = '', v = '') { return faro.forbids('modals') ? null : faro.dialog?.('prompt', String(m), String(v)) ?? null; }, moveTo() {}, moveBy() {}, resizeTo() {}, resizeBy() {} });

// ---------------------------------------------------------------------- almacenamiento

class Storage {}
const LIMIT = 5 * 1024 * 1024;
const storage = (area) => {
  const map = new Map(faro.loadStorage?.(area) ?? []);
  let version = faro.storageVersion();
  // Otro documento del mismo origen puede haber guardado algo mientras tanto.
  const fresh = () => { const now = faro.storageVersion(); if (now !== version) { version = now; const all = faro.loadStorage?.(area); if (all) { map.clear(); for (const [k, v] of all) map.set(k, v); } } };
  const save = () => { faro.saveStorage?.(area, [...map]); version = faro.storageVersion(); };
  const methods = {
    getItem: (k) => map.get(String(k)) ?? null, key: (i) => [...map.keys()][i >>> 0] ?? null, clear() { map.clear(); save(); }, removeItem(k) { if (map.delete(String(k))) save(); },
    setItem(k, v) { k = String(k); v = String(v); let size = k.length + v.length; for (const [a, b] of map) if (a !== k) size += a.length + b.length; if (size > LIMIT) faro.fail('QuotaExceededError', `Failed to execute 'setItem' on 'Storage': Setting the value of '${k}' exceeded the quota.`); map.set(k, v); save(); },
  };
  return new Proxy(Object.create(Storage.prototype), {
    get(t, k) { fresh(); if (k === 'length') return map.size; if (typeof k === 'string' && Object.hasOwn(methods, k)) return methods[k]; return typeof k === 'string' && map.has(k) ? map.get(k) : Reflect.get(t, k); },
    set(t, k, v) { fresh(); methods.setItem(k, v); return true; }, has: (t, k) => fresh() || map.has(k) || k in methods || Reflect.has(t, k), deleteProperty(t, k) { fresh(); methods.removeItem(k); return true; },
    ownKeys: () => (fresh(), [...map.keys()]), getOwnPropertyDescriptor: (t, k) => (fresh(), map.has(k) ? { value: map.get(k), writable: true, enumerable: true, configurable: true } : undefined),
    defineProperty(t, k, d) { methods.setItem(k, d.value); return true; },
  });
};
expose(Storage);
for (const [name, area] of [['localStorage', 'local'], ['sessionStorage', 'session']]) {
  let own;
  Object.defineProperty(G, name, { enumerable: true, configurable: true, get() {
    if (faro.origin() === 'null' && faro.forbids('origin')) faro.fail('SecurityError', `Failed to read the '${name}' property from 'Window': The document is sandboxed and lacks the 'allow-same-origin' flag.`);
    return (own ??= storage(area));
  } });
}

// ---------------------------------------------------------------------- navegador

class Navigator {}
let clip = '';
G.navigator = Object.assign(new Navigator(), {
  userAgent: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Faro/0.1 Chrome/159.0.0.0 Safari/537.36', appVersion: '5.0 (Macintosh)', appName: 'Netscape', appCodeName: 'Mozilla', product: 'Gecko', productSub: '20030107', vendor: '', platform: 'MacIntel',
  language: 'es-ES', languages: Object.freeze(['es-ES', 'es']), onLine: true, cookieEnabled: true, doNotTrack: null, hardwareConcurrency: 4, maxTouchPoints: 0, webdriver: false, pdfViewerEnabled: false, plugins: [], mimeTypes: [], deviceMemory: 8,
  clipboard: { writeText(s) { clip = String(s); faro.copy?.(clip); return Promise.resolve(); }, readText() { return Promise.resolve(faro.paste?.() ?? clip); } },
  permissions: { query: () => Promise.resolve({ state: 'denied', addEventListener() {}, removeEventListener() {} }) }, userActivation: { isActive: false, hasBeenActive: false },
  sendBeacon(url, data) { G.fetch(url, { method: 'POST', body: data }).catch(() => {}); return true; }, vibrate: () => false, javaEnabled: () => false, getBattery: () => Promise.reject(new DOMException('', 'NotSupportedError')),
});
expose(Navigator);
G.clientInformation = G.navigator;

// ---------------------------------------------------------------------- avisos de la página

faro.hook('resized', () => { fire(G, 'resize'); fire(G.visualViewport, 'resize'); faro.checkMedia(); });
faro.hook('shown', () => fire(document, 'visibilitychange', Event, { bubbles: true }));
faro.hook('loaded', () => { if (location.hash) reach(); fire(G, 'pageshow', PageTransitionEvent, { persisted: false }); });
