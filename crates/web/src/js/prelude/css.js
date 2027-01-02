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
  registerProperty() {}, highlights: new faro.real.Map(),
};
Object.defineProperty(G.CSS, Symbol.toStringTag, { value: 'CSS' });
G.getComputedStyle = function getComputedStyle(e, pseudo) {
  if (!faro.isElement(e)) throw new TypeError("Failed to execute 'getComputedStyle' on 'Window': parameter 1 is not of type 'Element'.");
  return faro.computedStyle(e, pseudo);
};

// ---------------------------------------------------------------------- hojas y reglas

/**
 * Lo de dentro de una hoja, `{ owner, path, node, known, rules, list }`: el elemento que la nombra y el camino hasta ella, las reglas que ya tienen
 * objeto y las que enseña.
 */
const where = (sheet) => faro.need(sheet, 'CSSStyleSheet');
/** Lo de dentro de una regla, `{ kind, sheet, id, parent, rules, list }`, y lo que dice de ella la parte de Rust: [tipo, texto, selector o condición]. */
const inside = (rule, name = 'CSSRule') => faro.need(rule, name);
const about = (rule, name) => { const { sheet, id } = inside(rule, name), { owner, path } = where(sheet); return faro.rule(owner, path, id); };
const listRules = faro.listing('CSSRuleList');
const wrap = (sheet, id, parent) => {
  const { owner, path, known } = where(sheet);
  let rule = known.get(id);
  if (rule) return rule;
  const kind = faro.rule(owner, path, id)[0], [C, brand] = kinds[kind] ?? plain, own = { kind, sheet, id, parent, rules: null, list: null };
  if (C === CSSKeyframesRule) { own.rules = []; rule = faro.listOf(C.prototype, 'CSSKeyframesRule', own.rules); faro.store(rule, brand, own); fill(own, sheet, rule); } else rule = faro.record(C.prototype, brand, own);
  known.set(id, rule);
  return rule;
};
/** Pone las reglas de una hoja (`parent` es `null`) o de una regla en el array que enseña. */
const fill = (own, sheet, parent) => { const { owner, path } = where(sheet), ids = faro.rules(owner, path, parent ? own.id : undefined), { rules } = own; for (let i = 0; i < ids.length; i++) rules[i] = wrap(sheet, ids[i], parent); rules.length = ids.length; };
const children = (own, sheet, parent) => { if (!own.list) { if (!own.rules) { own.rules = []; fill(own, sheet, parent); } own.list = listRules(own.rules); } return own.list; };
const insert = (own, sheet, parent, rule, at) => {
  const { owner, path } = where(sheet), wrong = faro.insertRule(owner, path, parent ? own.id : undefined, String(rule), at >>>= 0);
  if (wrong) faro.fail(wrong === 'Index' ? 'IndexSizeError' : wrong === 'Hierarchy' ? 'HierarchyRequestError' : 'SyntaxError', `Failed to execute 'insertRule' on 'CSSStyleSheet': Failed to parse the rule '${rule}'.`);
  if (own.rules) own.rules.splice(at, 0, wrap(sheet, faro.rules(owner, path, parent ? own.id : undefined, at), parent));
  return at;
};
const remove = (own, sheet, parent, at) => {
  const { owner, path } = where(sheet);
  if (faro.deleteRule(owner, path, parent ? own.id : undefined, at >>> 0)) faro.fail('IndexSizeError', `Failed to execute 'deleteRule' on 'CSSStyleSheet': The index provided (${at}) is larger than the maximum index.`);
  own.rules?.splice(at >>> 0, 1);
};
const CSSRule = faro.closed('CSSRule', null, { get type() { return TYPES[inside(this).kind] ?? 0; }, get cssText() { return about(this)[1]; }, set cssText(v) {}, get parentRule() { return inside(this).parent; }, get parentStyleSheet() { return inside(this).sheet; } });
faro.constants(CSSRule, { STYLE_RULE: 1, CHARSET_RULE: 2, IMPORT_RULE: 3, MEDIA_RULE: 4, FONT_FACE_RULE: 5, PAGE_RULE: 6, KEYFRAMES_RULE: 7, KEYFRAME_RULE: 8, MARGIN_RULE: 9, NAMESPACE_RULE: 10, COUNTER_STYLE_RULE: 11, SUPPORTS_RULE: 12, FONT_FEATURE_VALUES_RULE: 14 });
const TYPES = { CSSStyleRule: 1, CSSImportRule: 3, CSSMediaRule: 4, CSSFontFaceRule: 5, CSSPageRule: 6, CSSKeyframesRule: 7, CSSKeyframeRule: 8, CSSNamespaceRule: 10, CSSSupportsRule: 12 };
/** Cada clase de regla y a qué clases pertenecen sus objetos, que se mira al leer cada propiedad. */
const plain = [CSSRule, 'CSSRule'], kinds = { __proto__: null };
const kind = (name, [Base, brand] = plain, members = {}) => (kinds[name] = [faro.closed(name, Base, members), `${name} ${brand}`]);
/** Lo que tienen las que llevan otras dentro. */
const grouping = (name) => ({
  get cssRules() { const own = inside(this, name); return children(own, own.sheet, this); },
  insertRule(rule, at = 0) { const own = inside(this, name); return insert(own, own.sheet, this, rule, at); }, deleteRule(at) { const own = inside(this, name); remove(own, own.sheet, this, at); },
});
/** Y las que llevan declaraciones. */
const styled = (name, read = faro.ruleStyle) => ({ get style() { const { sheet, id } = inside(this, name), { owner, path } = where(sheet); return read(owner, [...path, id]); }, set style(v) { this.style.cssText = v; } });
const head = (what, name) => faro.mixin(kinds[name][0].prototype, { get [what]() { return about(this, name)[2]; } });
const groups = kind('CSSGroupingRule', plain, grouping('CSSGroupingRule')), conditions = kind('CSSConditionRule', groups);
kind('CSSStyleRule', plain, {
  get selectorText() { return about(this, 'CSSStyleRule')[2]; }, set selectorText(v) { const { sheet, id } = inside(this, 'CSSStyleRule'), { owner, path } = where(sheet); faro.setSelector(owner, path, id, String(v)); },
});
faro.mixin(kinds.CSSStyleRule[0].prototype, styled('CSSStyleRule')); faro.mixin(kinds.CSSStyleRule[0].prototype, grouping('CSSStyleRule'));
kind('CSSMediaRule', conditions, {
  get media() { const { sheet, id } = inside(this, 'CSSMediaRule'), { owner, path } = where(sheet); return medias(this, () => faro.rule(owner, path, id)[2], (text) => faro.setRuleMedia(owner, path, id, text)); }, set media(v) { this.media.mediaText = v; },
});
for (const name of ['CSSSupportsRule', 'CSSContainerRule']) kind(name, conditions);
kind('CSSLayerBlockRule', groups);
for (const name of ['CSSLayerStatementRule', 'CSSNamespaceRule', 'CSSPropertyRule']) kind(name);
kind('CSSFontFaceRule', plain, styled('CSSFontFaceRule', faro.fontFaceStyle));
/** Lo que se puede escribir en un `@position-try`. */
const PLACINGS = ['margin', 'inset', 'top', 'right', 'bottom', 'left', 'position-anchor', 'position-area', 'place-self', 'align-self', 'justify-self'];
for (const side of ['top', 'right', 'bottom', 'left']) PLACINGS.push('margin-' + side);
for (const axis of ['block', 'inline']) for (const what of ['margin', 'inset']) for (const end of ['', '-start', '-end']) PLACINGS.push(`${what}-${axis}${end}`);
for (const size of ['width', 'height', 'block-size', 'inline-size']) PLACINGS.push(size, 'min-' + size, 'max-' + size);
const CSSPositionTryDescriptors = faro.closed('CSSPositionTryDescriptors', CSSStyleDeclaration);
for (const name of PLACINGS) for (const own of new Set([name.replace(/-./g, (s) => s[1].toUpperCase()), name])) faro.properties(CSSPositionTryDescriptors.prototype, { [own]: { get() { return this.getPropertyValue(name); }, set(v) { this.setProperty(name, v); } } });
kind('CSSPositionTryRule', plain, styled('CSSPositionTryRule', (owner, path) => Object.setPrototypeOf(faro.ruleStyle(owner, path, true), CSSPositionTryDescriptors.prototype)));
kind('CSSPageRule', groups, styled('CSSPageRule'));
kind('CSSKeyframeRule', plain, { get keyText() { const css = about(this, 'CSSKeyframeRule')[1]; return css.slice(0, css.indexOf('{')).trim(); } });
faro.mixin(kinds.CSSKeyframeRule[0].prototype, styled('CSSKeyframeRule'));
/** Los momentos de un fotograma, como los escribe `keyText`; nada si no se entiende. */
const offsets = (key) => {
  const out = [];
  for (const part of String(key).split(',')) {
    const t = part.trim().toLowerCase(), n = t === 'from' ? 0 : t === 'to' ? 100 : t.endsWith('%') ? Number(t.slice(0, -1) || NaN) : NaN;
    if (!(n >= 0 && n <= 100)) return '';
    out.push(n + '%');
  }
  return out.join(', ');
};
const lastRule = (all, key) => { const wanted = offsets(key); for (let i = all.length - 1; wanted && i >= 0; i--) if (all[i].keyText === wanted) return i; return -1; };
const frames = (rule) => inside(rule, 'CSSKeyframesRule');
// `regla[0]` es su primer fotograma: es a la vez una regla y la lista de las suyas.
const [CSSKeyframesRule] = kind('CSSKeyframesRule', plain, {
  get cssRules() { const own = frames(this); return children(own, own.sheet, this); },
  appendRule(rule) { const own = frames(this), { owner, path } = where(own.sheet); faro.appendKeyframe(owner, path, own.id, String(rule)); fill(own, own.sheet, this); },
  deleteRule(key) { const own = frames(this), at = lastRule(own.rules, key); if (at >= 0) remove(own, own.sheet, this, at); },
  findRule(key) { const { rules } = frames(this); return rules[lastRule(rules, key)] ?? null; },
});
faro.listMembers(CSSKeyframesRule.prototype, 'CSSKeyframesRule', false, Array.prototype.values);
kind('CSSImportRule', plain, { get styleSheet() { const { sheet: from, id } = inside(this, 'CSSImportRule'), { owner, path } = where(from); return sheet(owner, [...path, id]); } });
head('conditionText', 'CSSConditionRule'); head('name', 'CSSLayerBlockRule'); head('name', 'CSSKeyframesRule'); head('name', 'CSSPositionTryRule'); head('href', 'CSSImportRule');
/** Las consultas de una hoja o de una regla. `read` y `write` dicen de dónde salen y a dónde van los cambios. */
const mediaLists = new WeakMap();
const split = (items, text) => { let n = 0; for (const m of text.split(',')) { const t = m.trim(); if (t) items[n++] = t; } items.length = n; };
const editMedia = (list, what, medium, isRemoval) => {
  const { read, write } = faro.need(list, 'MediaList'), edited = faro.editMedia(read(), String(medium), isRemoval);
  if (!edited) faro.fail('NotFoundError', `Failed to execute '${what}' on 'MediaList': Failed to delete '${medium}'.`);
  write(edited.join(', '));
};
const listMedia = faro.listing('MediaList', {
  get mediaText() { const { items, read } = faro.need(this, 'MediaList'); split(items, read()); return items.join(', '); }, set mediaText(v) { faro.need(this, 'MediaList').write(String(v ?? '')); },
  appendMedium(medium) { editMedia(this, 'appendMedium', medium, false); }, deleteMedium(medium) { editMedia(this, 'deleteMedium', medium, true); }, toString() { return this.mediaText; },
});
const medias = (owner, read, write) => {
  let list = mediaLists.get(owner);
  if (!list) { const items = []; mediaLists.set(owner, list = faro.store(listMedia(items, () => split(items, read())), 'MediaList', { items, read, write })); }
  return list;
};
const byElement = (sheet) => faro.need(sheet, 'StyleSheet');
const StyleSheet = faro.closed('StyleSheet', null, {
  get type() { byElement(this); return 'text/css'; }, get href() { return byElement(this).owner.href || null; }, get ownerNode() { const { owner, node } = byElement(this); return node ? null : owner; }, get parentStyleSheet() { byElement(this); return null; }, get title() { return byElement(this).owner.title || null; },
  get media() {
    const { owner, path } = byElement(this);
    // La de un `@import` es la de su regla; la de las demás, el atributo de su elemento.
    if (path.length) { const from = path.slice(0, -1), id = path[path.length - 1]; return medias(this, () => faro.ruleMedia(owner, from, id), (text) => faro.setRuleMedia(owner, from, id, text)); }
    return medias(this, () => owner.getAttribute('media') ?? '', (text) => owner.setAttribute('media', text));
  }, set media(v) { this.media.mediaText = v; },
  get disabled() { return faro.sheetDisabled(byElement(this).owner); }, set disabled(v) { faro.sheetDisabled(byElement(this).owner, !!v); },
});
const contents = (owner, path, node = null) => ({ owner, path, node, known: new Map(), rules: null, list: null });
class CSSStyleSheet {
  constructor(o = {}) {
    // Las que se crean con `new` se nombran con un `<style>` que no llega a estar en ningún sitio.
    const node = document.createElement('style'), { media, disabled } = o ?? {};
    if (media !== undefined) node.setAttribute('media', String(media.mediaText ?? media));
    faro.constructSheet(node, '');
    if (disabled) faro.sheetDisabled(node, true);
    faro.store(this, sheetBrand, contents(node, [], node));
  }
  get ownerRule() { where(this); return null; } get cssRules() { return children(where(this), this, null); } get rules() { return children(where(this), this, null); }
  addRule(selector, style, at = this.cssRules.length) { this.insertRule(`${selector}{${style}}`, at); return -1; } deleteRule(at) { remove(where(this), this, null, at); }
  insertRule(rule, at = 0) { return insert(where(this), this, null, rule, at); } removeRule(at = 0) { this.deleteRule(at); }
  replace(css) { try { this.replaceSync(css); return Promise.resolve(this); } catch (e) { return Promise.reject(e); } }
  replaceSync(css) {
    const own = where(this);
    if (!own.node) faro.fail('NotAllowedError', "Failed to execute 'replaceSync' on 'CSSStyleSheet': Can't call replaceSync on non-constructed CSSStyleSheets.");
    faro.constructSheet(own.node, String(css)); own.known.clear();
    if (own.rules) fill(own, this, null);
  }
}
const sheetBrand = 'CSSStyleSheet StyleSheet';
Object.setPrototypeOf(CSSStyleSheet, StyleSheet); Object.setPrototypeOf(CSSStyleSheet.prototype, StyleSheet.prototype);
expose(CSSStyleSheet);
const listSheets = faro.listing('StyleSheetList'), sheetLists = new WeakMap();
const sheets = new WeakMap();
/** La de un elemento, o la que importa por ese camino. Si su elemento cambia lo que dice, es otra. */
const MAIN = [];
const sheet = (owner, path = MAIN, serial = faro.hasSheet(owner)) => {
  let known = sheets.get(owner);
  if (known?.serial !== serial) { known = { serial, main: null, imported: new Map() }; sheets.set(owner, known); }
  if (!path.length) return (known.main ??= faro.record(CSSStyleSheet.prototype, sheetBrand, contents(owner, path)));
  const key = path.join();
  let found = known.imported.get(key);
  if (!found) known.imported.set(key, found = faro.record(CSSStyleSheet.prototype, sheetBrand, contents(owner, path)));
  return found;
};
/** Siempre la misma lista para cada documento o raíz de sombra. Las hojas vienen y van con sus elementos: se mira cada vez cuáles hay. */
faro.sheetList = (root) => {
  let list = sheetLists.get(root);
  if (!list) { const all = []; sheetLists.set(root, list = listSheets(all, () => { const owners = faro.sheetOwners(root); for (let i = 0; i < owners.length; i++) all[i] = sheet(owners[i]); all.length = owners.length; })); }
  return list;
};
// `adoptedStyleSheets` es una lista de verdad: cambiarla con `push` o con un índice también cuenta.
const adoptions = new WeakMap();
faro.adoptedSheets = (root, list) => {
  const check = (s) => {
    const own = faro.peek(s, 'CSSStyleSheet');
    if (!own) throw new TypeError("Failed to set an indexed property on 'ObservableArray': Failed to convert value to 'CSSStyleSheet'.");
    if (!own.node) faro.fail('NotAllowedError', "Failed to set the 'adoptedStyleSheets' property: Can't adopt non-constructed stylesheets.");
    if (own.owner.ownerDocument !== (root.ownerDocument ?? root)) faro.fail('NotAllowedError', `Failed to set the 'adoptedStyleSheets' property on '${root.ownerDocument ? 'ShadowRoot' : 'Document'}': Sharing constructed stylesheets in multiple documents is not allowed`);
    return s;
  };
  if (list) list = Array.from(list, check);
  if (!adoptions.has(root)) {
    const target = [], tell = () => faro.adoptSheets(root, target.filter(Boolean).map((s) => where(s).owner));
    adoptions.set(root, [new Proxy(target, {
      set(t, k, v) { if (typeof k === 'string' && String(k >>> 0) === k) check(v); t[k] = v; tell(); return true; },
      deleteProperty(t, k) { delete t[k]; tell(); return true; },
    }), target, tell]);
  }
  const [proxy, target, tell] = adoptions.get(root);
  if (list) { target.splice(0, target.length, ...list); tell(); }
  return proxy;
};
const own = { get() { const serial = faro.hasSheet(this); return serial ? sheet(this, [], serial) : null; } };
html('HTMLStyleElement', { sheet: own, media: text('media'), type: text('type'), blocking: faro.blocking, disabled: { get() { return faro.sheetDisabled(this); }, set(v) { faro.sheetDisabled(this, !!v); } } });
faro.properties(G.SVGStyleElement.prototype, { type: text('type'), media: text('media'), title: text('title'), sheet: own, disabled: { get() { return faro.sheetDisabled(this); }, set(v) { faro.sheetDisabled(this, !!v); } } });
// `prefetch` es de las que se atienden sin hacer nada: las páginas a las que se les dice que no lo piden por su cuenta, y eso sí gasta.
const RELATIONS = 'stylesheet icon apple-touch-icon apple-touch-icon-precomposed alternate canonical next manifest preload modulepreload prefetch preconnect dns-prefetch';
html('HTMLLinkElement', {
  blocking: faro.blocking,
  sheet: own, imageSizes: text('imagesizes'), imageSrcset: text('imagesrcset'), charset: text('charset'), rev: text('rev'), target: text('target'), href: link('href'), rel: text('rel'), media: text('media'), type: text('type'), as: text('as'), hreflang: text('hreflang'), integrity: text('integrity'), crossOrigin: text('crossorigin'), disabled: flag('disabled'),
  relList: { get() { return faro.tokens(this, 'rel', RELATIONS); }, set(v) { this.rel = v; } }, sizes: { get() { return faro.tokens(this, 'sizes'); } }, referrerPolicy: text('referrerpolicy'), fetchPriority: text('fetchpriority'),
});

// ---------------------------------------------------------------------- matchMedia

/** Todas las listas, con lo que valían, y las que tienen quien las oiga, que avisan aunque la página no las guarde. */
const queries = new faro.LooseMap(), heard = new Set();
class MediaQueryList extends EventTarget {
  #query;
  constructor(query) { super(); this.#query = query; }
  get matches() { return faro.matchMedia(this.#query)[0]; } get media() { return faro.matchMedia(this.#query)[1]; }
  addListener(f) { this.addEventListener('change', f); } removeListener(f) { this.removeEventListener('change', f); }
}
faro.handlers(MediaQueryList.prototype, ['change']);
expose(MediaQueryList);
G.matchMedia = function matchMedia(query) { const list = new MediaQueryList(String(query)); queries.set(list, list.matches); return list; };
faro.hook('heard', (o, isHeard) => { if (isHeard && queries.has(o)) heard.add(o); else heard.delete(o); });
faro.checkMedia = () => {
  const lists = queries.keys();
  for (let i = 0; i < lists.length; i++) {
    const list = lists[i], before = queries.get(list), { matches, media } = list;
    if (matches !== before) { queries.set(list, matches); faro.fire(list, 'change', faro.Events.MediaQueryListEvent, { matches, media }); }
  }
};

// ---------------------------------------------------------------------- observadores

/**
 * Los que miran algo, aparte los que miran tamaños, y quién mira cada cosa. Lo mirado sujeta a su observador y no al revés: con lo último que mira
 * desaparece él.
 */
const sizing = new faro.LooseMap(), sighting = new faro.LooseMap(), watchers = new WeakMap(), { DOMRectReadOnly } = G;
const watch = (o, kin, isOn) => { isOn ? kin.set(o, true) : kin.delete(o); faro.watchFrames(sizing.size + sighting.size > 0); };
/** Es de otro documento, casi siempre de un marco: lo que le pase no se nota en este. */
const isForeign = (e) => e.ownerDocument !== document;
const look = (o, e, kin) => {
  let all = watchers.get(e); if (!all) watchers.set(e, all = new Set());
  all.add(o); watch(o, kin, true);
  if (isForeign(e)) faro.watchOthers();
};
const leave = (o, e) => { watchers.get(e)?.delete(o); };
const box = (r) => faro.record(DOMRectReadOnly.prototype, 'DOMRectReadOnly', r[0], r[1], r[2], r[3]), needsNew = (args, count, what) => { if (args.length < count) throw new TypeError(`Failed to ${what}: ${count} argument required, but only ${args.length} present.`); };
/** Lo que comparten: lo de dentro es `{ callback, targets, … }`, y `kin` son todos los de su clase que miran algo. `add` dice si es algo nuevo. */
const observer = (name, members) => {
  const inside = (o) => faro.need(o, name), fail = (what, why) => { throw new TypeError(`Failed to ${what}: parameter 1 is not of type '${why}'.`); };
  const c = { [name]: class {
    constructor(callback, o = null) {
      needsNew(arguments, 1, `construct '${name}'`);
      if (typeof callback !== 'function') fail(`construct '${name}'`, 'Function');
      faro.store(this, name, { callback, targets: new faro.LooseMap(), ...members.start?.(o ?? {}) });
    }
    observe(e, o) {
      const own = inside(this), what = `execute 'observe' on '${name}'`;
      needsNew(arguments, 1, what);
      if (!faro.isElement(e)) fail(what, 'Element');
      // Mirar otra vez lo que ya se mira no es nada, y hay webs que lo hacen miles de veces.
      if (members.add(own, e, o, what)) look(this, e, members.kin);
    }
    unobserve(e) {
      const own = inside(this), what = `execute 'unobserve' on '${name}'`;
      needsNew(arguments, 1, what);
      if (!faro.isElement(e)) fail(what, 'Element');
      members.drop?.(own, e);
      own.targets.delete(e); leave(this, e);
      if (!own.targets.size) watch(this, members.kin, false);
    }
    disconnect() {
      const own = inside(this), all = own.targets.keys();
      for (let i = 0; i < all.length; i++) leave(this, all[i]);
      members.clear?.(own);
      own.targets.clear(); if (own.queue) own.queue = [];
      watch(this, members.kin, false);
    }
  } }[name];
  expose(c);
  return c;
};
/** Avisa de lo que se ha juntado. */
const tell = (o, { callback, targets }, kin, list) => {
  try { if (list.length) Reflect.apply(callback, o, [list, o]); } catch (e) { faro.report(e); } finally { if (!targets.size) watch(o, kin, false); }
};

const SizePart = faro.dataClass('ResizeObserverSize', ['inlineSize', 'blockSize']);
const Resized = faro.dataClass('ResizeObserverEntry', ['target', 'contentRect', 'contentBoxSize', 'borderBoxSize', 'devicePixelContentBoxSize']);
const BOXES = ['content-box', 'border-box', 'device-pixel-content-box'], LOOP = 'ResizeObserver loop completed with undelivered notifications.';
/** Lo que mide la caja que se vigila: la de contenido, la de borde o la de contenido en puntos de la pantalla. */
const sizeOf = (e, box, all) => box === BOXES[0] ? [all[2], all[3]] : box === BOXES[1] ? [all[4], all[5]] : faro.sizeInPoints(e, true);
/** Lo que se cuenta de un elemento que ha cambiado, tal como quedó al recolocar por última vez. */
const resized = (e, known) => {
  const all = faro.sizes(e, true), points = faro.sizeInPoints(e, true), isVertical = all[6];
  const size = (w, h) => Object.freeze([faro.record(SizePart.prototype, SizePart.brand, isVertical ? h : w, isVertical ? w : h)]);
  known.last = sizeOf(e, known.box, all);
  return faro.record(Resized.prototype, Resized.brand, e, box([all[0], all[1], all[2], all[3]]), size(all[2], all[3]), size(all[4], all[5]), size(points[0], points[1]));
};
observer('ResizeObserver', {
  kin: sizing,
  add(own, e, o, what) {
    if (o != null && typeof o !== 'object' && typeof o !== 'function') throw new TypeError(`Failed to ${what}: The provided value is not of type 'ResizeObserverOptions'.`);
    const box = o?.box === undefined ? BOXES[0] : faro.oneOf(o.box, BOXES, 'ResizeObserverBoxOptions', `Failed to ${what}: Failed to read the 'box' property from 'ResizeObserverOptions': `);
    if (own.targets.get(e)?.box === box) return false;
    // Con otra caja es como dejar de mirarlo y volver.
    own.targets.delete(e);
    own.targets.set(e, { box, last: null });
    // Lo de un dibujo y lo de otro documento pueden cambiar de tamaño sin que aquí se recoloque nada. Y los puntos de la pantalla dependen también de dónde cae.
    own.isRestless ||= isForeign(e) || faro.isDrawing(e) || box === BOXES[2];
    return true;
  },
});
/**
 * Avisa de los tamaños que han cambiado. Lo que cambien al avisar se mira otra vez antes de dibujar, pero solo más adentro de lo que se acaba de contar: así
 * se acaba siempre. Devuelve si queda algo para el siguiente fotograma. `isSettled`: desde la última vez no se ha recolocado nada, aunque algo se haya movido.
 */
faro.hook('sizes', (isSettled) => {
  let depth = 0, isLate = false;
  for (;;) {
    const all = sizing.keys(), found = [];
    let next = Infinity;
    isLate = false;
    for (let i = 0; i < all.length; i++) {
      const own = faro.need(all[i], 'ResizeObserver'), targets = isSettled && !own.isRestless ? [] : own.targets.keys(), list = [];
      for (let j = 0; j < targets.length; j++) {
        const e = targets[j], known = own.targets.get(e), { last } = known, now = sizeOf(e, known.box, faro.sizes(e));
        if (last && last[0] === now[0] && last[1] === now[1]) continue;
        const at = faro.depth(e);
        if (at > depth) { list[list.length] = [e, known]; next = Math.min(next, at); } else isLate = true;
      }
      if (list.length) found[found.length] = [all[i], own, list];
    }
    if (!found.length) break;
    for (let i = 0; i < found.length; i++) {
      const [o, own, list] = found[i], news = [];
      // Al avisar a otro se ha podido dejar de mirar alguno.
      for (let j = 0; j < list.length; j++) if (own.targets.get(list[j][0]) === list[j][1]) news[news.length] = resized(list[j][0], list[j][1]);
      tell(o, own, sizing, news);
    }
    depth = next;
    isSettled = false;
  }
  if (isLate) faro.pageError(LOOP);
  return isLate;
});

const Crossed = faro.dataClass('IntersectionObserverEntry', ['time', ['rootBounds', (r) => r && box(r)], ['boundingClientRect', box], ['intersectionRect', box], 'isIntersecting', 'isVisible', 'intersectionRatio', 'target']), NOWHERE = [0, 0, 0, 0];
/** Los cuatro lados de `rootMargin`: cuánto, y si es en tantos por ciento. */
const marginOf = (given) => {
  const what = "Failed to construct 'IntersectionObserver': ", parts = String(given ?? '0px').split(' ').filter(Boolean).map((t) => {
    const n = parseFloat(t), isShare = t.endsWith('%');
    if (!Number.isFinite(n) || (n !== 0 && !isShare && !t.endsWith('px'))) faro.fail('SyntaxError', `${what}rootMargin must be specified in absolute length units or percent.`);
    return [n, isShare];
  });
  if (parts.length > 4) faro.fail('SyntaxError', `${what}Extra text found at the end of rootMargin.`);
  const [a = [0, false], b = a, c = a, d = b] = parts;
  return [a, b, c, d];
};
const thresholdsOf = (given) => {
  const what = "Failed to construct 'IntersectionObserver': ", list = (given !== null && typeof given === 'object' ? [...given] : [given ?? 0]).map(Number);
  for (const n of list) {
    if (!Number.isFinite(n)) throw new TypeError(`${what}Failed to read the 'threshold' property from 'IntersectionObserverInit': The provided double value is non-finite.`);
    if (n < 0 || n > 1) throw new RangeError(`${what}Threshold values must be numbers between 0 and 1`);
  }
  return Object.freeze(list.length ? list.sort((a, b) => a - b) : [0]);
};
const IntersectionObserver = observer('IntersectionObserver', {
  kin: sighting,
  start(o) {
    const root = o.root ?? null, margin = marginOf(o.rootMargin), thresholds = thresholdsOf(o.threshold);
    return { root, margin, thresholds, queue: [], sights: faro.newSights(null, margin, thresholds) };
  },
  add({ targets, sights }, e) { if (targets.has(e)) return false; targets.set(e, faro.addSight(sights, e)); return true; },
  drop: ({ targets, sights }, e) => { const number = targets.get(e); if (number) faro.removeSight(sights, number); },
  clear: ({ sights }) => faro.clearSights(sights),
});
const crossing = (f) => ({ get() { return f(faro.need(this, 'IntersectionObserver')); } });
faro.properties(IntersectionObserver.prototype, {
  root: crossing((own) => own.root), rootMargin: crossing(({ margin }) => margin.map(([n, isShare]) => n + (isShare ? '%' : 'px')).join(' ')), scrollMargin: crossing(() => '0px 0px 0px 0px'),
  thresholds: crossing((own) => own.thresholds), delay: crossing(() => 0), trackVisibility: crossing(() => false),
});
faro.mixin(IntersectionObserver.prototype, { takeRecords() { const own = faro.need(this, 'IntersectionObserver'), { queue } = own; own.queue = []; return queue; } });

/** Los crea el registro de cambios. */
const Changed = faro.dataClass('MutationRecord', ['type', 'target', 'addedNodes', 'removedNodes', 'previousSibling', 'nextSibling', 'attributeName', 'attributeNamespace', 'oldValue']);
faro.register('MutationRecord', Changed.prototype);
/** Avisa de lo que ha entrado en pantalla o ha salido. */
faro.hook('sights', () => {
  const all = sighting.keys();
  for (let i = 0; i < all.length; i++) {
    const own = faro.need(all[i], 'IntersectionObserver'), { root, queue, sights } = own, news = faro.crossed(sights, root);
    for (let j = 1; news && j < news.length; j += 5) {
      const edge = news[0], target = news[j], place = news[j + 1], part = news[j + 2], ratio = news[j + 3], level = news[j + 4];
      queue[queue.length] = faro.record(Crossed.prototype, Crossed.brand, faro.now(), edge && (place ? edge : NOWHERE), place ?? NOWHERE, part ?? NOWHERE, part !== null && level > 1, false, ratio, target);
    }
    own.queue = [];
    tell(all[i], own, sighting, queue);
  }
});
