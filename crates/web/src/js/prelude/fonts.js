// `FontFace` y `document.fonts`. Las fuentes de verdad las lleva `webfonts.rs`; aquí están los objetos que ven los guiones y sus promesas.
const G = globalThis, { expose, mixin } = faro;
const NAMES = ['family', 'style', 'weight', 'stretch', 'unicodeRange', 'variant', 'featureSettings', 'variationSettings', 'display', 'ascentOverride', 'descentOverride', 'lineGapOverride', 'sizeAdjust'];
const CSS = ['font-family', 'font-style', 'font-weight', 'font-stretch', 'unicode-range', 'font-variant', 'font-feature-settings', 'font-variation-settings', 'font-display', 'ascent-override', 'descent-override', 'line-gap-override', 'size-adjust'];
const inner = new WeakMap(), byKey = new Map(), offered = new Set();
const of = (f) => { const i = inner.get(f); if (!i) throw new TypeError('Illegal invocation'); return i; };
const failure = (name, message) => new DOMException(message, name);

const settle = (f, i, state) => {
  i.status = state;
  if (state === 'loaded') i.loaded.resolve(f);
  else if (state === 'error') i.loaded.reject(i.error ?? failure('NetworkError', 'A network error occurred.'));
};
const born = (f, key, status, says, isCss, src) => {
  const i = { key, status: 'unloaded', says, isCss, src, given: new Map(), loaded: Promise.withResolvers(), error: null };
  // Si nadie mira cómo acaba, no es un error de la página.
  i.loaded.promise.catch(() => {});
  inner.set(f, i);
  if (key) byKey.set(key, isCss ? f : new WeakRef(f));
  if (status !== 'unloaded') settle(f, i, status);
  return f;
};
const byNumber = (key) => { const f = byKey.get(key); return f instanceof WeakRef ? f.deref() : f; };

class FontFace {
  constructor(family, source, descriptors = {}) {
    if (arguments.length < 2) throw new TypeError(`Failed to construct 'FontFace': 2 arguments required, but only ${arguments.length} present.`);
    const given = new Map([['font-family', String(family)]]), isData = source instanceof ArrayBuffer || ArrayBuffer.isView(source);
    NAMES.forEach((name, n) => { if (n && descriptors?.[name] !== undefined) given.set(CSS[n], String(descriptors[name])); });
    let src = null;
    if (!isData) src = String(source);
    const [key, status, says] = faro.fontNew(src === null ? [...given] : [...given, ['src', src]], isData ? faro.bytesOf(source) : null);
    born(this, key, 'unloaded', says, false, src);
    const i = of(this); i.given = given;
    if (status === 'error') { i.error = failure('SyntaxError', isData && key ? 'Invalid font data in ArrayBuffer.' : 'The font face could not be parsed.'); settle(this, i, 'error'); } else if (status === 'loaded') settle(this, i, 'loaded');
  }
  get status() { return of(this).status; }
  get loaded() { return of(this).loaded.promise; }
  load() { const i = of(this); if (i.status === 'unloaded') { faro.fontLoad(i.key); if (i.status === 'unloaded') starts(this, i); } return i.loaded.promise; }
}
NAMES.forEach((name, n) => Object.defineProperty(FontFace.prototype, name, {
  enumerable: true, configurable: true, get() { return of(this).says[n]; },
  set(v) {
    const i = of(this), given = new Map(i.given).set(CSS[n], String(v));
    if (i.isCss) return;
    const says = faro.fontDescribe(i.key, i.src === null ? [...given] : [...given, ['src', i.src]]);
    if (!says) throw failure('SyntaxError', `Failed to set the '${name}' property on 'FontFace': Failed to set '${v}' as a property value.`);
    i.given = given; i.says = says;
  },
}));

class FontFaceSetLoadEvent extends Event {
  #faces; constructor(type, o = {}) { super(type, o); this.#faces = Object.freeze([...(o?.fontfaces ?? [])]); } get fontfaces() { return this.#faces; }
}
class FontFaceSet extends EventTarget { constructor() { throw new TypeError("Failed to construct 'FontFaceSet': Illegal constructor"); } }

const pending = new Set();
let ready = Promise.withResolvers(), isReady = false, isAsking = false, good = [], bad = [];
/** Las de las hojas de estilos, con el mismo objeto cada vez. */
const fromSheets = () => {
  const list = faro.fontsOfSheets(), keys = new Set(list.map((x) => x[0]));
  for (const [key, f] of byKey) if (!(f instanceof WeakRef) && !keys.has(key)) byKey.delete(key);
  return list.map(([key, status, says]) => { const old = byKey.get(key); return old ?? born(Object.create(FontFace.prototype), key, status === 'loading' ? 'unloaded' : status, says, true, null); });
};
const all = () => [...fromSheets(), ...offered];
const has = (f) => offered.has(f) || (inner.get(f)?.isCss === true && byKey.get(of(f).key) === f);
/** Cuando no falta ninguna y la página ha terminado de cargar, se avisa una vez. */
const rest = () => {
  if (isAsking) return;
  isAsking = true;
  faro.queueTask(() => {
    isAsking = false;
    if (pending.size || (G.document && document.readyState !== 'complete')) return;
    const [done, failed] = [good, bad]; good = []; bad = [];
    if (done.length || failed.length) faro.fire(fonts, 'loadingdone', FontFaceSetLoadEvent, { fontfaces: done });
    if (failed.length) faro.fire(fonts, 'loadingerror', FontFaceSetLoadEvent, { fontfaces: failed });
    if (!isReady) { isReady = true; ready.resolve(fonts); }
  });
};
const starts = (f, i) => {
  if (i.status !== 'unloaded') return;
  i.status = 'loading';
  if (!has(f)) return;
  if (!pending.size) { if (isReady) { ready = Promise.withResolvers(); isReady = false; } faro.queueTask(() => faro.fire(fonts, 'loading', FontFaceSetLoadEvent, { fontfaces: [] })); }
  pending.add(f);
};
const wanted = (font, text, method) => {
  const keys = faro.fontsFor(String(font), text === undefined ? ' ' : String(text));
  if (!keys) throw failure('SyntaxError', `Failed to execute '${method}' on 'FontFaceSet': Could not resolve '${font}' as a font.`);
  const list = all();
  return list.filter((f) => keys.includes(of(f).key));
};
mixin(FontFaceSet.prototype, {
  get status() { return pending.size || good.length || bad.length ? 'loading' : 'loaded'; }, get ready() { return ready.promise; }, get size() { return all().length; },
  has(f) { fromSheets(); return has(f); },
  add(f) {
    const i = of(f);
    if (i.isCss) { if (has(f)) return this; throw failure('InvalidModificationError', "Failed to execute 'add' on 'FontFaceSet': Cannot add a CSS-connected FontFace."); }
    if (!offered.has(f)) { offered.add(f); faro.fontOffer(i.key, true); if (i.status === 'loading') { i.status = 'unloaded'; starts(f, i); } }
    return this;
  },
  delete(f) { const i = of(f); if (i.isCss || !offered.delete(f)) return false; faro.fontOffer(i.key, false); if (pending.delete(f)) rest(); return true; },
  clear() { for (const f of [...offered]) this.delete(f); },
  check(font, text) { return wanted(font, text, 'check').every((f) => of(f).status === 'loaded'); },
  load(font, text) { try { return Promise.all(wanted(font, text, 'load').map((f) => f.load())); } catch (e) { return Promise.reject(e); } },
  forEach(call, self) { for (const f of all()) call.call(self, f, f, this); },
  values() { return all()[Symbol.iterator](); }, entries() { return all().map((f) => [f, f])[Symbol.iterator](); },
});
for (const name of ['keys', Symbol.iterator]) Object.defineProperty(FontFaceSet.prototype, name, { value: FontFaceSet.prototype.values, configurable: true, writable: true });
expose(FontFace, FontFaceSet, FontFaceSetLoadEvent);
faro.handlers(FontFaceSet.prototype, ['loading', 'loadingdone', 'loadingerror']);
const fonts = Object.setPrototypeOf(new EventTarget(), FontFaceSet.prototype);
faro.fonts = fonts;
G.addEventListener('load', rest, { once: true });

faro.hook('fontNews', (list) => {
  fromSheets();
  for (let n = 0; n < list.length; n += 2) {
    const f = byNumber(list[n]), state = list[n + 1];
    if (!f) continue;
    const i = of(f);
    if (state === 'loading') { starts(f, i); continue; }
    if (i.status === 'loaded' || i.status === 'error') continue;
    settle(f, i, state);
    if (pending.delete(f)) (state === 'loaded' ? good : bad).push(f);
  }
  if (!pending.size) rest();
});
