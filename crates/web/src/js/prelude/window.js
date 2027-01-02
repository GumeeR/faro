// `window`: el tiempo, la dirección, el historial, el almacenamiento y lo que queda.
const G = globalThis, { expose, fire } = faro;

// Lo que la página conoce como su ventana. En un marco no es el objeto global, sino uno que hay delante y que no cambia al ir a otro documento.
let ownFrame, parentFrame;
faro.start(() => { [ownFrame, parentFrame] = faro.ownFrame(); });
const self = () => faro.frameWindow(ownFrame);
const windows = { window: self, self, frames: self, parent: () => (faro.isClosed() ? null : faro.frameWindow(parentFrame)), top: () => (faro.isClosed() ? null : faro.frameWindow(0)) };
for (const name in windows) Object.defineProperty(G, name, { get: windows[name], set(v) { if (name !== 'window' && name !== 'top') Object.defineProperty(G, name, { value: v, writable: true, configurable: true, enumerable: true }); }, enumerable: true, configurable: true });
faro.mixin(G, { get name() { return faro.frameName(); }, set name(v) { faro.setFrameName(String(v)); }, get closed() { return faro.isClosed(); }, get length() { return faro.childCount(); }, set length(v) { Object.defineProperty(G, 'length', { value: v, writable: true, configurable: true, enumerable: true }); }, get frameElement() { return faro.frameElement(); }, get origin() { return faro.origin(); } });
Object.assign(G, { status: '', opener: null, isSecureContext: faro.isSecure(), crossOriginIsolated: false, external: {}, event: undefined });
const Window = { Window: class extends EventTarget { constructor() { throw new TypeError('Illegal constructor'); } } }.Window;
expose(Window);
Object.setPrototypeOf(G, Window.prototype);
// Los marcos, por su número o por su nombre, y los elementos con `id` son variables globales, siempre que nadie más use ese nombre.
Object.setPrototypeOf(Window.prototype, faro.windowNames(EventTarget.prototype));

const live = (members) => faro.mixin(G, members);
live({
  get innerWidth() { return faro.viewport(0); }, get innerHeight() { return faro.viewport(1); }, get outerWidth() { return faro.viewport(0); }, get outerHeight() { return faro.viewport(1); }, get devicePixelRatio() { return faro.viewport(2); },
  get scrollX() { return faro.scrollOf(document)[0]; }, get scrollY() { return faro.scrollOf(document)[1]; }, get pageXOffset() { return G.scrollX; }, get pageYOffset() { return G.scrollY; },
  get screenX() { return 0; }, get screenY() { return 0; }, get screenLeft() { return 0; }, get screenTop() { return 0; }, ...faro.scrolling(() => document),
});
for (const n of ['scroll', 'scrollTo', 'scrollBy']) { const f = G[n]; G[n] = (...args) => f.apply(G, args); }
const Screen = faro.closed('Screen', EventTarget), Turned = faro.closed('ScreenOrientation', EventTarget, {
  // Como en un ordenador de mesa: la pantalla no se puede girar.
  lock(orientation) {
    const ways = ['any', 'natural', 'landscape', 'portrait', 'portrait-primary', 'portrait-secondary', 'landscape-primary', 'landscape-secondary'];
    if (!arguments.length) return Promise.reject(new TypeError("Failed to execute 'lock' on 'ScreenOrientation': 1 argument required, but only 0 present."));
    if (!ways.includes(String(orientation))) return Promise.reject(new TypeError(`Failed to execute 'lock' on 'ScreenOrientation': The provided value '${orientation}' is not a valid enum value of type OrientationLockType.`));
    return Promise.reject(new DOMException('screen.orientation.lock() is not available on this device.', 'NotSupportedError'));
  },
  unlock() {},
});
faro.handlers(Turned.prototype, ['change']);
const orientation = faro.target(Turned.prototype, 'ScreenOrientation'), side = (i) => ({ get() { faro.need(this, 'Screen'); return faro.viewport(i); } });
faro.endow(orientation, 'ScreenOrientation', { angle: 0, type: 'landscape-primary' });
faro.properties(Screen.prototype, { availWidth: side(0), availHeight: side(1), width: side(0), height: side(1) });
G.screen = faro.target(Screen.prototype, 'Screen');
faro.endow(G.screen, 'Screen', { colorDepth: 24, pixelDepth: 24, availLeft: 0, availTop: 0, orientation });
class VisualViewport extends EventTarget { get width() { return faro.viewport(0); } get height() { return faro.viewport(1); } get scale() { return 1; } get offsetLeft() { return 0; } get offsetTop() { return 0; } get pageLeft() { return G.scrollX; } get pageTop() { return G.scrollY; } }
faro.handlers(VisualViewport.prototype, ['resize', 'scroll']);
expose(VisualViewport);
G.visualViewport = new VisualViewport();

// ---------------------------------------------------------------------- tiempo

Object.assign(G, {
  setTimeout(f, ms = 0, ...args) { return faro.setTimer(f, +ms || 0, false, args); }, setInterval(f, ms = 0, ...args) { return faro.setTimer(f, +ms || 0, true, args); },
  clearTimeout(id) { faro.clearTimer(id); }, clearInterval(id) { faro.clearTimer(id); },
  requestAnimationFrame(f) { return faro.requestFrame(f); }, cancelAnimationFrame(id) { faro.cancelFrame(id); }, queueMicrotask(f) { faro.queueMicrotask(f); },
  cancelIdleCallback(id) { faro.clearTimer(id); },
  reportError(e) { faro.report(e); },
});
/** Con esto se crean los que no puede crear la página. */
const made = Symbol('hecho');
/** Lo demás se le pone con las medidas de la carga. */
class Performance extends EventTarget {
  constructor(key) { if (key !== made) throw new TypeError("Failed to construct 'Performance': Illegal constructor"); super(); faro.store(this, 'Performance', true); }
  now() { return faro.now(); } get timeOrigin() { faro.need(this, 'Performance'); return origin; } toJSON() { return { timeOrigin: origin }; }
}
let origin = 0;
faro.start(() => { origin = Date.now(); });
expose(Performance);
G.performance = new Performance(made);

// ---------------------------------------------------------------------- dirección e historial

const go = (url, replaces = false) => {
  const now = faro.pageUrl(), to = faro.url(String(url), faro.baseUrl())?.[0];
  if (!to) faro.fail('SyntaxError', `Failed to set the 'href' property on 'Location': '${url}' is not a valid URL.`);
  if (to.startsWith('javascript:')) { faro.evaluate(decodeURIComponent(to.slice(11))); return; }
  if (to.includes('#') && faro.bareUrl(to) === faro.bareUrl(now)) { jump(to, now, replaces); return; }
  faro.navigate(to, null, null, '', null, replaces);
};
/** Va a otro punto de la misma página. */
const jump = (to, now, replaces = false) => {
  if (to !== now) { if (replaces) entries[at] = [to, null]; else { entries.splice(at + 1); entries.push([to, null]); at++; faro.pushStep(); } faro.setPageUrl(to); }
  reach();
  if (to !== now) faro.queueTask(() => { fire(G, 'popstate', PopStateEvent, { state: entries[at][1] }); fire(G, 'hashchange', HashChangeEvent, { oldURL: now, newURL: to }); });
};
/** Lo que señala la dirección, mientras exista. */
let marked = null;
const reach = () => {
  const id = decodeURIComponent(location.hash.slice(1)), e = id ? document.getElementById(id) ?? document.querySelector(`a[name="${CSS.escape(id)}"]`) : null;
  const old = marked?.deref();
  if (old) faro.setState(old, 'target', false);
  marked = e && new WeakRef(e);
  // Ahí se queda el foco, o lo pierde quien lo tuviera, y de ahí sale el tabulador: así sirve un «saltar al contenido».
  if (e) { faro.setState(e, 'target', true); e.scrollIntoView(); faro.focus(faro.focusTarget(e)); faro.setTabStart(e); } else if (!id || id.toLowerCase() === 'top') G.scrollTo(0, 0);
};
/** `location.hash = …`. Vaciarla deja la almohadilla puesta: sin ella sería otra dirección, y habría que volver a cargar la página. Si ya dice eso, nada. */
const point = (v) => {
  const now = faro.pageUrl(), to = faro.changeUrl(now, 'hash', String(v))[0], whole = to.includes('#') ? to : to + '#';
  if (faro.url(whole)[10] !== faro.url(now)[10]) go(whole);
};
class Location {}
faro.stringList = faro.listing('DOMStringList', { contains(s) { s = String(s); for (let i = 0; i < this.length; i++) if (this[i] === s) return true; return false; } });
const location = new Location();
for (const [i, name] of ['href', 'origin', 'protocol', 'username', 'password', 'host', 'hostname', 'port', 'pathname', 'search', 'hash'].entries()) {
  if (name === 'username' || name === 'password') continue;
  Object.defineProperty(location, name, { enumerable: true, get: () => faro.url(faro.pageUrl())[i], set: name === 'origin' ? undefined : name === 'hash' ? point : (v) => go(name === 'href' ? v : faro.changeUrl(faro.pageUrl(), name, String(v))[0]) });
}
faro.mixin(location, { assign(v) { go(v); }, replace(v) { go(v, true); }, reload() { faro.navigate(faro.pageUrl(), null, null, '', null, true); }, toString() { return this.href; } });
for (const n of ['assign', 'replace', 'reload', 'toString']) Object.defineProperty(location, n, { enumerable: false });
location.ancestorOrigins = faro.stringList([]);
expose(Location);
Object.defineProperty(G, 'location', { get: () => location, set: (v) => go(v), enumerable: true, configurable: faro.isWorker() });
// La única propiedad que es del propio documento: nadie la puede cambiar por otra, ni un elemento que se llame así.
Object.defineProperty(document, 'location', { get: () => location, set: (v) => go(v), enumerable: true });
let entries, at;
faro.start(() => {
  entries = [[faro.pageUrl(), null]]; at = 0;
  const kept = faro.isWorker() ? null : faro.keptSteps(); if (!kept) return;
  const list = kept[1]; at = kept[0]; entries.length = 0;
  for (let i = 0; i < list.length; i += 2) entries.push([list[i], list[i + 1] && faro.unpack([[], list[i + 1]])[0]]);
});
/** La página se va a soltar: hay que recordar por dónde ha pasado. */
faro.hook('keepSteps', () => faro.keepSteps(at, entries.flatMap(([url, state]) => [url, state === null ? null : faro.pack(state, "'pushState' on 'History'")[1]])));
// Hay páginas que usan las funciones de `history` de un `<iframe>` con el suyo: manda el objeto, no de dónde sale la función.
const put = Symbol.for('faro.put');
class History {
  constructor(key) { if (key !== made) throw new TypeError("Failed to construct 'History': Illegal constructor"); faro.extend(this, 'History', ['auto']); }
  static { faro.slots(this.prototype, 'History', 0, { scrollRestoration: (v) => (v === 'auto' || v === 'manual' ? v : undefined) }); }
  get length() { faro.need(this, 'History'); return faro.steps() + 1; } get state() { faro.need(this, 'History'); return entries[at][1]; }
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
  if (to !== now && faro.bareUrl(to) === faro.bareUrl(now)) { reach(); fire(G, 'hashchange', HashChangeEvent, { oldURL: now, newURL: to }); }
});
faro.hook('jump', (to, replaces) => jump(to, faro.pageUrl(), replaces));
Object.defineProperty(G, 'history', { value: new History(made), enumerable: true, configurable: true });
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

for (const [name, area] of [['localStorage', 'local'], ['sessionStorage', 'session']]) {
  let own;
  Object.defineProperty(G, name, { enumerable: true, configurable: true, get() {
    if (faro.origin() === 'null' && faro.forbids('origin')) faro.fail('SecurityError', `Failed to read the '${name}' property from 'Window': The document is sandboxed and lacks the 'allow-same-origin' flag.`);
    return (own ??= faro.storage(area));
  } });
}

// ---------------------------------------------------------------------- navegador

const languages = Object.freeze(faro.languages()), NAVIGATOR = 'Navigator';
let clip = '';
const Clipboard = faro.closed('Clipboard', EventTarget, {
  readText() { return Promise.resolve(faro.paste?.() ?? clip); },
  writeText(s) { if (!faro.isActivated()) return Promise.reject(new DOMException('Clipboard write was blocked due to lack of user activation.', 'NotAllowedError')); clip = String(s); faro.copy(clip); return Promise.resolve(); },
});
const activation = faro.record(faro.closed('UserActivation').prototype, 'UserActivation');
faro.endow(activation, 'UserActivation', { hasBeenActive: false, isActive: false });
const Navigator = faro.closed(NAVIGATOR, null, {
  get globalPrivacyControl() { faro.need(this, NAVIGATOR); return faro.wantsPrivacy(); }, get appVersion() { faro.need(this, NAVIGATOR); return faro.userAgent().slice('Mozilla/'.length); },
  javaEnabled() { faro.need(this, NAVIGATOR); return false; }, sendBeacon(url, data) { faro.need(this, NAVIGATOR); G.fetch(url, { method: 'POST', body: data }).catch(() => {}); return true; }, vibrate(pattern) { faro.need(this, NAVIGATOR); return false; },
});
faro.agentOf(Navigator.prototype, NAVIGATOR);
G.navigator = faro.record(Navigator.prototype, NAVIGATOR);
faro.endow(G.navigator, NAVIGATOR, {
  appName: 'Netscape', appCodeName: 'Mozilla', product: 'Gecko', productSub: '20030107', vendor: '', platform: 'MacIntel', language: languages[0], languages, onLine: true, cookieEnabled: true, doNotTrack: null,
  hardwareConcurrency: 4, maxTouchPoints: 0, webdriver: false, pdfViewerEnabled: false, deviceMemory: 8, clipboard: faro.target(Clipboard.prototype, 'Clipboard'), userActivation: activation,
});
faro.mediaMembers();
/** La batería, que siempre está enchufada y llena: así no se sabe nada del equipo. */
const Battery = faro.closed('BatteryManager', EventTarget);
faro.fields(Battery.prototype, 'BatteryManager', ['charging', 'chargingTime', 'dischargingTime', 'level'], 0);
faro.handlers(Battery.prototype, ['chargingchange', 'chargingtimechange', 'dischargingtimechange', 'levelchange']);
let battery;
Navigator.prototype.getBattery = function getBattery() {
  if (!battery) { battery = Object.setPrototypeOf(new EventTarget(), Battery.prototype); faro.extend(battery, 'BatteryManager', [true, 0, Infinity, 1]); }
  return Promise.resolve(battery);
};
G.clientInformation = G.navigator;

// ---------------------------------------------------------------------- avisos de la página

faro.hook('resized', () => { fire(G, 'resize'); fire(G.visualViewport, 'resize'); faro.checkMedia(); });
faro.hook('shown', () => fire(document, 'visibilitychange', Event, { bubbles: true }));
faro.hook('loaded', () => { if (location.hash) reach(); fire(G, 'pageshow', PageTransitionEvent, { persisted: false }); });
