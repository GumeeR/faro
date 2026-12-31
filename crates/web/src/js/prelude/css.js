// `CSS`, las hojas de estilos, `matchMedia` y los observadores de tamaño y de visibilidad.
const G = globalThis, { text, flag, link } = faro.reflect, { html, expose } = faro;

const hex = '0123456789abcdef', isWord = (c) => (c >= '0' && c <= '9') || (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || c === '-' || c === '_' || c >= '\u0080';
const code = (c) => { let n = c.charCodeAt(0), out = ''; do { out = hex[n & 15] + out; n >>= 4; } while (n); return '\\' + out + ' '; };
G.CSS = {
  supports: (name, value) => faro.supports(String(name), value === undefined ? undefined : String(value)),
  escape(v) {
    v = String(v); let out = '';
    for (let i = 0; i < v.length; i++) {
      const c = v[i], n = c.charCodeAt(0), isDigit = c >= '0' && c <= '9';
      if (!n) out += '\ufffd'; else if (n < 32 || n === 127 || (isDigit && (!i || (i === 1 && v[0] === '-')))) out += code(c); else out += isWord(c) && !(v === '-') ? c : '\\' + c;
    }
    return out;
  },
  registerProperty() {}, highlights: new Map(),
};
Object.defineProperty(G.CSS, Symbol.toStringTag, { value: 'CSS' });
G.getComputedStyle = function getComputedStyle(e, pseudo) {
  if (!faro.isElement(e)) throw new TypeError("Failed to execute 'getComputedStyle' on 'Window': parameter 1 is not of type 'Element'.");
  return faro.computedStyle(e, pseudo);
};

// ---------------------------------------------------------------------- hojas y reglas

const made = Symbol('regla');
class CSSRuleList extends Array { item(i) { return this[i] ?? null; } }
class CSSRule {
  constructor(key, sheet, id, parent) { if (key !== made) throw new TypeError('Illegal constructor'); Object.defineProperty(this, '_', { value: { sheet, id, parent } }); }
  get cssText() { return faro.rule(...this._.sheet._, this._.id)[1]; } set cssText(v) {}
  get parentStyleSheet() { return this._.sheet; } get parentRule() { return this._.parent; }
  get type() { return TYPES[this.constructor.name] ?? 0; }
}
const TYPES = { CSSStyleRule: 1, CSSImportRule: 3, CSSMediaRule: 4, CSSFontFaceRule: 5, CSSPageRule: 6, CSSKeyframesRule: 7, CSSKeyframeRule: 8, CSSNamespaceRule: 10, CSSSupportsRule: 12 };
const rules = new WeakMap();
const wrap = (sheet, id, parent) => {
  const known = rules.get(sheet) ?? rules.set(sheet, new Map()).get(sheet);
  if (!known.has(id)) { const [kind] = faro.rule(...sheet._, id); known.set(id, new (kinds[kind] ?? CSSRule)(made, sheet, id, parent)); }
  return known.get(id);
};
const children = (sheet, parent) => { const out = new CSSRuleList(); for (const id of faro.rules(...sheet._, parent?._.id)) out.push(wrap(sheet, id, parent)); return out; };
const insert = (sheet, parent, rule, at) => {
  const wrong = faro.insertRule(...sheet._, parent?._.id, String(rule), at >>> 0);
  if (wrong) faro.fail(wrong === 'Index' ? 'IndexSizeError' : wrong === 'Hierarchy' ? 'HierarchyRequestError' : 'SyntaxError', `Failed to execute 'insertRule' on 'CSSStyleSheet': Failed to parse the rule '${rule}'.`);
  return at >>> 0;
};
const remove = (sheet, parent, at) => { if (faro.deleteRule(...sheet._, parent?._.id, at >>> 0)) faro.fail('IndexSizeError', `Failed to execute 'deleteRule' on 'CSSStyleSheet': The index provided (${at}) is larger than the maximum index.`); };
class CSSGroupingRule extends CSSRule {
  get cssRules() { return children(this._.sheet, this); }
  insertRule(rule, at = 0) { return insert(this._.sheet, this, rule, at); } deleteRule(at) { remove(this._.sheet, this, at); }
}
const styled = (Base) => class extends Base { get style() { const [owner, path] = this._.sheet._; return faro.ruleStyle(owner, [...path, this._.id]); } set style(v) { this.style.cssText = v; } };
class CSSStyleRule extends styled(CSSGroupingRule) { get selectorText() { return faro.rule(...this._.sheet._, this._.id)[2]; } set selectorText(v) { faro.setSelector(...this._.sheet._, this._.id, String(v)); } }
class CSSConditionRule extends CSSGroupingRule { get conditionText() { return faro.rule(...this._.sheet._, this._.id)[2]; } }
class CSSMediaRule extends CSSConditionRule { get media() { return medias(this.conditionText); } }
class CSSSupportsRule extends CSSConditionRule {}
class CSSContainerRule extends CSSConditionRule {}
class CSSLayerBlockRule extends CSSGroupingRule {}
class CSSLayerStatementRule extends CSSRule {}
class CSSFontFaceRule extends CSSRule {}
class CSSPageRule extends styled(CSSRule) {}
class CSSNamespaceRule extends CSSRule {}
class CSSPropertyRule extends CSSRule {}
class CSSKeyframeRule extends styled(CSSRule) { get keyText() { return this.cssText.slice(0, this.cssText.indexOf('{')).trim(); } }
class CSSKeyframesRule extends CSSRule { get name() { return faro.rule(...this._.sheet._, this._.id)[2]; } get cssRules() { return children(this._.sheet, this); } }
class CSSImportRule extends CSSRule { get href() { return faro.rule(...this._.sheet._, this._.id)[2]; } get styleSheet() { const [owner, path] = this._.sheet._; return sheet(owner, [...path, this._.id]); } }
const kinds = { CSSStyleRule, CSSMediaRule, CSSSupportsRule, CSSContainerRule, CSSLayerBlockRule, CSSLayerStatementRule, CSSFontFaceRule, CSSPageRule, CSSNamespaceRule, CSSPropertyRule, CSSKeyframeRule, CSSKeyframesRule, CSSImportRule };
class MediaList extends Array { get mediaText() { return this.join(', '); } item(i) { return this[i] ?? null; } toString() { return this.mediaText; } }
const medias = (v) => { const out = new MediaList(); for (const m of v.split(',')) if (m.trim()) out.push(m.trim()); return out; };
class StyleSheet {}
class CSSStyleSheet extends StyleSheet {
  #node = null;
  constructor(owner, path) {
    super();
    if (!faro.isElement(owner)) {
      // Las que se crean con `new` se nombran con un `<style>` que no llega a estar en ningún sitio.
      const o = owner ?? {};
      owner = this.#node = document.createElement('style'); path = [];
      if (o.media !== undefined) owner.setAttribute('media', String(o.media.mediaText ?? o.media));
      faro.constructSheet(owner, '');
      if (o.disabled) faro.sheetDisabled(owner, true);
    }
    Object.defineProperty(this, '_', { value: [owner, path] });
  }
  get type() { return 'text/css'; } get ownerNode() { return this.#node ? null : this._[0]; } get href() { return this._[0].href || null; } get title() { return this._[0].title || null; } get parentStyleSheet() { return null; } get ownerRule() { return null; }
  get media() { return medias(this._[0].getAttribute('media') ?? ''); }
  get disabled() { return faro.sheetDisabled(this._[0]); } set disabled(v) { faro.sheetDisabled(this._[0], !!v); }
  get cssRules() { return children(this); } get rules() { return this.cssRules; }
  insertRule(rule, at = 0) { return insert(this, null, rule, at); } deleteRule(at) { remove(this, null, at); }
  addRule(selector, style, at = this.cssRules.length) { this.insertRule(`${selector}{${style}}`, at); return -1; } removeRule(at = 0) { this.deleteRule(at); }
  replaceSync(css) {
    if (!this.#node) faro.fail('NotAllowedError', "Failed to execute 'replaceSync' on 'CSSStyleSheet': Can't call replaceSync on non-constructed CSSStyleSheets.");
    faro.constructSheet(this.#node, String(css)); rules.delete(this);
  }
  replace(css) { try { this.replaceSync(css); return Promise.resolve(this); } catch (e) { return Promise.reject(e); } }
  static isConstructed(s) { return #node in s && s.#node !== null; }
}
class StyleSheetList extends Array { item(i) { return this[i] ?? null; } }
expose(CSSRuleList, CSSRule, CSSGroupingRule, CSSConditionRule, ...Object.values(kinds), MediaList, StyleSheet, CSSStyleSheet, StyleSheetList);
const sheets = new WeakMap();
const sheet = (owner, path = []) => {
  const known = sheets.get(owner) ?? sheets.set(owner, new Map()).get(owner), key = path.join();
  if (!known.has(key)) known.set(key, new CSSStyleSheet(owner, path));
  return known.get(key);
};
faro.sheetList = (root) => { const out = new StyleSheetList(); for (const o of faro.sheetOwners(root)) out.push(sheet(o)); return out; };
// `adoptedStyleSheets` es una lista de verdad: cambiarla con `push` o con un índice también cuenta.
const adoptions = new WeakMap();
faro.adoptedSheets = (root, list) => {
  const check = (s) => {
    if (!(s instanceof CSSStyleSheet)) throw new TypeError("Failed to set an indexed property on 'ObservableArray': Failed to convert value to 'CSSStyleSheet'.");
    if (!CSSStyleSheet.isConstructed(s)) faro.fail('NotAllowedError', "Failed to set the 'adoptedStyleSheets' property: Can't adopt non-constructed stylesheets.");
    return s;
  };
  if (list) list = Array.from(list, check);
  if (!adoptions.has(root)) {
    const target = [], tell = () => faro.adoptSheets(root, target.filter(Boolean).map((s) => s._[0]));
    adoptions.set(root, [new Proxy(target, {
      set(t, k, v) { if (typeof k === 'string' && String(k >>> 0) === k) check(v); t[k] = v; tell(); return true; },
      deleteProperty(t, k) { delete t[k]; tell(); return true; },
    }), target, tell]);
  }
  const [proxy, target, tell] = adoptions.get(root);
  if (list) { target.splice(0, target.length, ...list); tell(); }
  return proxy;
};
const own = { get() { return faro.hasSheet(this) ? sheet(this) : null; } };
html('HTMLStyleElement', { sheet: own, media: text('media'), type: text('type'), disabled: { get() { return faro.sheetDisabled(this); }, set(v) { faro.sheetDisabled(this, !!v); } } });
html('HTMLLinkElement', {
  sheet: own, imageSizes: text('imagesizes'), imageSrcset: text('imagesrcset'), charset: text('charset'), rev: text('rev'), target: text('target'), href: link('href'), rel: text('rel'), media: text('media'), type: text('type'), as: text('as'), hreflang: text('hreflang'), integrity: text('integrity'), crossOrigin: text('crossorigin'), disabled: flag('disabled'),
  relList: { get() { return faro.tokens(this, 'rel'); }, set(v) { this.rel = v; } }, sizes: { get() { return faro.tokens(this, 'sizes'); } }, referrerPolicy: text('referrerpolicy'), fetchPriority: text('fetchpriority'),
});

// ---------------------------------------------------------------------- matchMedia

const queries = [];
class MediaQueryList extends EventTarget {
  #query;
  constructor(query) { super(); this.#query = query; }
  get matches() { return faro.matchMedia(this.#query)[0]; } get media() { return faro.matchMedia(this.#query)[1]; }
  addListener(f) { this.addEventListener('change', f); } removeListener(f) { this.removeEventListener('change', f); }
}
faro.handlers(MediaQueryList.prototype, ['change']);
expose(MediaQueryList);
G.matchMedia = function matchMedia(query) { const list = new MediaQueryList(String(query)); queries.push([new WeakRef(list), list.matches]); return list; };
faro.checkMedia = () => {
  for (const entry of [...queries]) {
    const list = entry[0].deref();
    if (!list) { queries.splice(queries.indexOf(entry), 1); continue; }
    const { matches, media } = list;
    if (matches !== entry[1]) { entry[1] = matches; faro.fire(list, 'change', G.MediaQueryListEvent, { matches, media }); }
  }
};

// ---------------------------------------------------------------------- observadores

const watching = new Set();
const watch = (o, on) => { on ? watching.add(o) : watching.delete(o); faro.watchFrames(watching.size > 0); };
class ResizeObserverSize { constructor(inlineSize, blockSize) { this.inlineSize = inlineSize; this.blockSize = blockSize; } }
class ResizeObserverEntry { constructor(o) { Object.assign(this, o); } }
const measure = (e, box) => {
  if (!faro.isRendered(e)) return [0, 0, 0, 0];
  const [, , bw, bh] = faro.rect(e);
  if (box === 'border-box') return [bw, bh, 0, 0];
  const s = getComputedStyle(e), n = (p) => parseFloat(s[p]) || 0;
  return [Math.max(0, bw - n('paddingLeft') - n('paddingRight') - n('borderLeftWidth') - n('borderRightWidth')), Math.max(0, bh - n('paddingTop') - n('paddingBottom') - n('borderTopWidth') - n('borderBottomWidth')), n('paddingLeft'), n('paddingTop')];
};
class ResizeObserver {
  #callback; #targets = new Map();
  constructor(callback) { if (typeof callback !== 'function') throw new TypeError("Failed to construct 'ResizeObserver': parameter 1 is not of type 'Function'."); this.#callback = callback; }
  observe(e, o) { this.#targets.set(e, { box: o?.box ?? 'content-box', last: null }); watch(this, true); }
  unobserve(e) { this.#targets.delete(e); watch(this, this.#targets.size > 0); }
  disconnect() { this.#targets.clear(); watch(this, false); }
  _check() {
    const out = [];
    for (const [target, known] of this.#targets) {
      const now = measure(target, known.box), key = now[0] + '×' + now[1];
      if (key === (known.last ?? '0×0')) continue;
      known.last = key;
      const [w, h, left, top] = measure(target, 'content-box'), [bw, bh] = measure(target, 'border-box'), size = [new ResizeObserverSize(w, h)];
      out.push(new ResizeObserverEntry({ target, contentRect: new DOMRect(left, top, w, h), contentBoxSize: size, borderBoxSize: [new ResizeObserverSize(bw, bh)], devicePixelContentBoxSize: size }));
    }
    if (out.length) this.#callback.call(this, out, this);
  }
}
class IntersectionObserverEntry { constructor(o) { Object.assign(this, o); } }
const cut = (a, b) => { const x = Math.max(a[0], b[0]), y = Math.max(a[1], b[1]), w = Math.min(a[0] + a[2], b[0] + b[2]) - x, h = Math.min(a[1] + a[3], b[1] + b[3]) - y; return w < 0 || h < 0 ? null : [x, y, w, h]; };
class IntersectionObserver {
  #callback; #targets = new Map(); #queue = []; #margin;
  constructor(callback, o = {}) {
    if (typeof callback !== 'function') throw new TypeError("Failed to construct 'IntersectionObserver': parameter 1 is not of type 'Function'.");
    this.#callback = callback;
    const list = [o.threshold ?? 0].flat().map(Number).sort((a, b) => a - b), m = String(o.rootMargin ?? '0px').split(' ').filter(Boolean);
    this.#margin = [m[0], m[1] ?? m[0], m[2] ?? m[0], m[3] ?? m[1] ?? m[0]];
    Object.defineProperties(this, { root: { value: o.root ?? null }, thresholds: { value: list.length ? list : [0] }, rootMargin: { value: this.#margin.join(' ') } });
  }
  observe(e) { if (!this.#targets.has(e)) this.#targets.set(e, -1); watch(this, true); } unobserve(e) { this.#targets.delete(e); watch(this, this.#targets.size > 0); } disconnect() { this.#targets.clear(); this.#queue = []; watch(this, false); }
  takeRecords() { const q = this.#queue; this.#queue = []; return q; }
  _check() {
    const isElement = faro.isElement(this.root), [vw, vh] = faro.viewport(), [x, y, w, h] = isElement ? faro.rect(this.root) : [0, 0, vw, vh];
    const [t, r, b, l] = this.#margin.map((m, i) => (m.endsWith('%') ? (parseFloat(m) / 100) * (i % 2 ? w : h) : parseFloat(m) || 0)), root = [x - l, y - t, w + l + r, h + t + b];
    for (const [target, before] of this.#targets) {
      const own = faro.rect(target);
      let seen = faro.isRendered(target) ? own : null;
      for (let e = target.parentElement; seen && e && e !== this.root && e !== document.body && e !== document.documentElement; e = e.parentElement) if (getComputedStyle(e).overflowX !== 'visible') seen = cut(seen, faro.rect(e));
      seen = seen && cut(seen, root);
      const area = own[2] * own[3], ratio = seen ? (area ? (seen[2] * seen[3]) / area : 1) : 0;
      const at = seen ? this.thresholds.filter((v) => ratio >= v).length || 0 : 0, state = seen ? at + 1 : 0;
      if (state === before) continue;
      this.#targets.set(target, state);
      this.#queue.push(new IntersectionObserverEntry({ target, time: performance.now(), isIntersecting: !!seen && (at > 0 || this.thresholds[0] === 0), intersectionRatio: ratio, boundingClientRect: new DOMRectReadOnly(...own), intersectionRect: new DOMRectReadOnly(...(seen ?? [0, 0, 0, 0])), rootBounds: new DOMRectReadOnly(...root) }));
    }
    if (this.#queue.length) this.#callback.call(this, this.takeRecords(), this);
  }
}
expose(ResizeObserver, ResizeObserverEntry, ResizeObserverSize, IntersectionObserver, IntersectionObserverEntry);
class MutationRecord {}
expose(MutationRecord);
faro.register('MutationRecord', MutationRecord.prototype);
faro.hook('frame', () => { for (const o of [...watching]) { try { o._check(); } catch (e) { faro.report(e); } } });
