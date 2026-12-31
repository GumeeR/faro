// Las interfaces de los elementos, y lo que comparten todos.
const G = globalThis, { text, flag, int, float, link, choice } = faro.reflect;

// ---------------------------------------------------------------------- Element: medidas, desplazamiento y foco

class DOMRectReadOnly {
  constructor(x = 0, y = 0, width = 0, height = 0) { this._ = [+x, +y, +width, +height]; Object.defineProperty(this, '_', { enumerable: false }); }
  get x() { return this._[0]; } get y() { return this._[1]; } get width() { return this._[2]; } get height() { return this._[3]; }
  get top() { return Math.min(this.y, this.y + this.height); } get bottom() { return Math.max(this.y, this.y + this.height); }
  get left() { return Math.min(this.x, this.x + this.width); } get right() { return Math.max(this.x, this.x + this.width); }
  toJSON() { const { x, y, width, height, top, right, bottom, left } = this; return { x, y, width, height, top, right, bottom, left }; }
  static fromRect(r = {}) { return new this(r.x, r.y, r.width, r.height); }
}
class DOMRect extends DOMRectReadOnly {
  get x() { return this._[0]; } set x(v) { this._[0] = +v; } get y() { return this._[1]; } set y(v) { this._[1] = +v; }
  get width() { return this._[2]; } set width(v) { this._[2] = +v; } get height() { return this._[3]; } set height(v) { this._[3] = +v; }
}
class DOMRectList extends Array { item(i) { return this[i] ?? null; } }
class DOMPointReadOnly {
  constructor(x = 0, y = 0, z = 0, w = 1) { Object.assign(this, { x: +x, y: +y, z: +z, w: +w }); }
  static fromPoint(p = {}) { return new this(p.x, p.y, p.z, p.w); }
  toJSON() { return { x: this.x, y: this.y, z: this.z, w: this.w }; }
}
class DOMPoint extends DOMPointReadOnly {}
faro.expose(DOMRectReadOnly, DOMRect, DOMRectList, DOMPointReadOnly, DOMPoint);
faro.rectList = (list) => { const out = new DOMRectList(); for (const r of list) out.push(new DOMRect(...r)); return out; };

/** A quién hay que mover cuando se pide mover un elemento: el de fuera del todo mueve la ventana. */
const scroller = (e) => (e === document.documentElement && document.compatMode === 'CSS1Compat') || (e === document.body && document.compatMode !== 'CSS1Compat') ? document : e;
const options = (args, now) => {
  if (args.length === 1 && typeof args[0] === 'object') return [args[0]?.left ?? now[0], args[0]?.top ?? now[1]];
  return args.length ? [args[0], args[1]] : now;
};
const number = (v) => (Number.isFinite(+v) ? +v : 0);
/** Mueve lo de dentro de un elemento: poco a poco si lo pide `how` o, cuando no dice nada, `scroll-behavior`. */
const move = (e, x, y, how) => faro.scrollTo(e, x, y, how === 'smooth' || (how !== 'instant' && faro.scrollsSmoothly(e)));
faro.scrolling = (find) => ({
  scroll(...args) { this.scrollTo(...args); },
  scrollTo(...args) { const e = find(this), [x, y] = options(args, faro.scrollOf(e)); move(e, number(x), number(y), args.length === 1 ? args[0]?.behavior : undefined); },
  scrollBy(...args) { const e = find(this), now = faro.scrollOf(e), [x, y] = options(args, [0, 0]); move(e, now[0] + number(x), now[1] + number(y), args.length === 1 ? args[0]?.behavior : undefined); },
});
const overflows = (e) => { const s = getComputedStyle(e); return s.overflowX !== 'visible' || s.overflowY !== 'visible'; };
const place = (how, from, to, size, extent) => {
  // Dónde tiene que quedar algo que va de `from` a `to` en una ventana de `size`.
  if (how === 'start') return from;
  if (how === 'end') return to - size;
  if (how === 'center') return (from + to) / 2 - size / 2;
  if (from >= 0 && to <= size) return 0;
  if (from < 0 && to > size) return 0;
  return (from < 0) === (extent <= size) ? from : to - size;
};
faro.mixin(Element.prototype, {
  ...faro.scrolling(scroller),
  getBoundingClientRect() { return new DOMRect(...faro.rect(this)); },
  getClientRects() { return faro.rectList(faro.rects(this)); },
  get clientLeft() { return faro.client(this)[0]; }, get clientTop() { return faro.client(this)[1]; },
  get clientWidth() { return faro.client(this)[2]; }, get clientHeight() { return faro.client(this)[3]; },
  get scrollWidth() { return faro.scrollSize(this)[0]; }, get scrollHeight() { return faro.scrollSize(this)[1]; },
  get scrollLeft() { return faro.scrollOf(scroller(this))[0]; }, set scrollLeft(v) { const e = scroller(this); move(e, number(v), faro.scrollOf(e)[1]); },
  get scrollTop() { return faro.scrollOf(scroller(this))[1]; }, set scrollTop(v) { const e = scroller(this); move(e, faro.scrollOf(e)[0], number(v)); },
  scrollIntoView(how = true) {
    const block = typeof how === 'object' ? how?.block ?? 'start' : how ? 'start' : 'end', inline = (typeof how === 'object' && how?.inline) || 'nearest', behavior = typeof how === 'object' ? how?.behavior : undefined;
    for (let e = this.parentElement; e; e = e.parentElement) {
      if (scroller(e) === document || !overflows(e)) continue;
      const [x, y, w, h] = faro.rect(this), [ex, ey] = faro.rect(e), [cl, ct, cw, ch] = faro.client(e);
      e.scrollBy({ left: place(inline, x - ex - cl, x + w - ex - cl, cw, w), top: place(block, y - ey - ct, y + h - ey - ct, ch, h), behavior });
    }
    const [x, y, w, h] = faro.rect(this), [vw, vh] = faro.viewport();
    G.scrollBy({ left: place(inline, x, x + w, vw, w), top: place(block, y, y + h, vh, h), behavior });
  },
  scrollIntoViewIfNeeded() { this.scrollIntoView({ block: 'nearest' }); },
  checkVisibility(o = {}) {
    if (!faro.isRendered(this)) return false;
    const s = getComputedStyle(this);
    return !((o.checkVisibilityCSS || o.visibilityProperty) && s.visibility !== 'visible') && !((o.checkOpacity || o.opacityProperty) && s.opacity === '0');
  },
  setPointerCapture(id) { faro.captured = this; }, releasePointerCapture(id) { if (faro.captured === this) faro.captured = null; }, hasPointerCapture(id) { return faro.captured === this; },
  requestFullscreen() { return Promise.reject(new TypeError('fullscreen error')); },
  getHTML() { return this.innerHTML; }, setHTMLUnsafe(html) { this.innerHTML = html; },
  computedStyleMap() { const s = getComputedStyle(this); return { get: (n) => s.getPropertyValue(n) }; },
});
faro.mixin(ShadowRoot.prototype, {
  get activeElement() { return faro.activeIn(this); }, get delegatesFocus() { return false; }, getHTML() { return this.innerHTML; },
  elementFromPoint(x, y) { return this.elementsFromPoint(x, y)[0] ?? null; },
  elementsFromPoint(x, y) { return faro.hit(x, y).filter((e) => e.getRootNode() === this); },
  get styleSheets() { return faro.sheetList(this); }, get adoptedStyleSheets() { return faro.adoptedSheets(this); }, set adoptedStyleSheets(v) { faro.adoptedSheets(this, v); },
});

const kebab = (name) => { let out = ''; for (const c of name) out += c >= 'A' && c <= 'Z' ? '-' + c.toLowerCase() : c; return out; };
const camel = (name) => { let out = ''; for (let i = 0; i < name.length; i++) { const n = name[i + 1]; if (name[i] === '-' && n >= 'a' && n <= 'z') { out += n.toUpperCase(); i++; } else out += name[i]; } return out; };
class DOMStringMap {}
const datasets = new WeakMap(), dataset = (e) => {
  if (!datasets.has(e)) datasets.set(e, new Proxy(new DOMStringMap(), {
    get: (t, k, r) => (typeof k === 'string' ? e.getAttribute('data-' + kebab(k)) ?? Reflect.get(t, k, r) : Reflect.get(t, k, r)),
    set(t, k, v) {
      k = String(k);
      for (let i = 0; i + 1 < k.length; i++) if (k[i] === '-' && k[i + 1] >= 'a' && k[i + 1] <= 'z') faro.fail('SyntaxError', `Failed to set a named property '${k}' on 'DOMStringMap': '${k}' is not a valid property name.`);
      e.setAttribute('data-' + kebab(k), v); return true;
    },
    has: (t, k) => (typeof k === 'string' && e.hasAttribute('data-' + kebab(k))) || Reflect.has(t, k),
    deleteProperty(t, k) { e.removeAttribute('data-' + kebab(String(k))); return true; },
    ownKeys: () => e.getAttributeNames().filter((n) => n.startsWith('data-')).map((n) => camel(n.slice(5))),
    getOwnPropertyDescriptor(t, k) { const value = typeof k === 'string' ? e.getAttribute('data-' + kebab(k)) : null; return value === null ? undefined : { value, writable: true, enumerable: true, configurable: true }; },
  }));
  return datasets.get(e);
};
faro.expose(DOMStringMap);
const styles = new WeakMap();
const inline = { get() { if (!styles.has(this)) styles.set(this, faro.inlineStyle(this)); return styles.get(this); }, set(v) { this.style.cssText = v; } };

// ---------------------------------------------------------------------- foco

const FOCUSABLE = ['BUTTON', 'INPUT', 'SELECT', 'TEXTAREA', 'IFRAME', 'SUMMARY'];
const isDisabled = (e) => ['BUTTON', 'INPUT', 'SELECT', 'TEXTAREA', 'FIELDSET'].includes(e.tagName) && e.matches(':disabled');
faro.isFocusable = (e) => faro.isElement(e) && e.isConnected && !isDisabled(e) && !e.closest('[inert]') && faro.isRendered(e)
  && (e.hasAttribute('tabindex') || (FOCUSABLE.includes(e.tagName) && e.type !== 'hidden') || ((e.tagName === 'A' || e.tagName === 'AREA') && e.hasAttribute('href')) || e.isContentEditable);
faro.focus = (e, byKeyboard = false) => {
  const old = faro.focused();
  if (e === old) return;
  const { FocusEvent } = G;
  const before = old && valueWhenFocused.get(old);
  // Lo que se estuviera componiendo se queda como está antes de irse.
  faro.settle?.(old);
  faro.setFocused(e, byKeyboard);
  faro.controls?.focused(e, old, byKeyboard === 'back' ? 'last' : 'first');
  if (old) {
    if (before !== undefined && before !== old.value) faro.fire(old, 'change', Event, { bubbles: true });
    faro.fire(old, 'blur', FocusEvent, { relatedTarget: e, composed: true });
    faro.fire(old, 'focusout', FocusEvent, { relatedTarget: e, bubbles: true, composed: true });
  }
  if (e && faro.focused() === e) {
    if (faro.isTextField(e)) valueWhenFocused.set(e, e.value);
    faro.fire(e, 'focus', FocusEvent, { relatedTarget: old, composed: true });
    faro.fire(e, 'focusin', FocusEvent, { relatedTarget: old, bubbles: true, composed: true });
  }
};
const valueWhenFocused = new WeakMap();
/** Ya se ha contado que un campo ha cambiado: al irse de él no hay que repetirlo. */
faro.noteValue = (e) => { if (valueWhenFocused.has(e)) valueWhenFocused.set(e, e.value); };
faro.activeIn = (root) => {
  let e = faro.focused();
  while (e && e.getRootNode() !== root) { const top = e.getRootNode(); e = faro.isShadow(top) ? top.host : null; }
  return e;
};
const focusing = {
  focus(o) { let e = this; const root = faro.shadowRoot(this); if (!faro.isFocusable(e) && root) e = [...root.querySelectorAll('*')].find(faro.isFocusable) ?? e; if (faro.isFocusable(e)) { faro.focus(e); if (!o?.preventScroll) e.scrollIntoView({ block: 'nearest' }); } },
  blur() { if (faro.focused() === this) faro.focus(null); },
};

// ---------------------------------------------------------------------- HTMLElement

const EDITABLE = ['true', 'false', 'plaintext-only', 'inherit'];
faro.mixin(HTMLElement.prototype, {
  ...focusing,
  click() {
    if (isDisabled(this)) return;
    faro.dispatch(this, new G.PointerEvent('click', { bubbles: true, cancelable: true, composed: true, view: faro.view(), detail: 0, pointerId: -1 }));
  },
  get dataset() { return dataset(this); },
  get innerText() { return faro.isRendered(this) ? faro.innerText(this) : this.textContent; },
  set innerText(v) {
    const parts = String(v ?? '').split('\r\n').join('\n').split('\r').join('\n').split('\n'), out = [];
    parts.forEach((p, i) => { if (i) out.push(document.createElement('br')); if (p) out.push(p); });
    this.replaceChildren(...out);
  },
  get outerText() { return this.innerText; },
  get offsetParent() { return faro.offsetParent(this); },
  get offsetLeft() { return faro.offset(this)[0]; }, get offsetTop() { return faro.offset(this)[1]; },
  get offsetWidth() { return faro.offset(this)[2]; }, get offsetHeight() { return faro.offset(this)[3]; },
  get isContentEditable() { return this.matches(':read-write') && !['INPUT', 'TEXTAREA'].includes(this.tagName); },
  attachInternals() { return new ElementInternals(this); },
  showPopover() { faro.togglePopover(this, true); }, hidePopover() { faro.togglePopover(this, false); },
  togglePopover(force) { const open = this.matches(':popover-open'); if ((force ?? !open) !== open) faro.togglePopover(this, !open); return !open; },
});
faro.properties(HTMLElement.prototype, {
  style: inline, title: text('title'), lang: text('lang'), accessKey: text('accesskey'), nonce: text('nonce'),
  dir: choice('dir', ['ltr', 'rtl', 'auto']), hidden: { get() { const v = this.getAttribute('hidden'); return v === null ? false : v.toLowerCase() === 'until-found' ? 'until-found' : true; }, set(v) { if (!v) this.removeAttribute('hidden'); else this.setAttribute('hidden', String(v).toLowerCase() === 'until-found' ? 'until-found' : ''); } }, inert: flag('inert'), autofocus: flag('autofocus'),
  translate: { get() { return this.closest('[translate]')?.getAttribute('translate') !== 'no'; }, set(v) { this.setAttribute('translate', v ? 'yes' : 'no'); } },
  spellcheck: { get() { return this.getAttribute('spellcheck') !== 'false'; }, set(v) { this.setAttribute('spellcheck', !!v); } },
  draggable: { get() { return this.getAttribute('draggable') === 'true' || (!this.hasAttribute('draggable') && (this.tagName === 'IMG' || (this.tagName === 'A' && this.hasAttribute('href')))); }, set(v) { this.setAttribute('draggable', !!v); } },
  contentEditable: choice('contenteditable', EDITABLE, 'inherit'), enterKeyHint: text('enterkeyhint'), inputMode: text('inputmode'), autocapitalize: text('autocapitalize'),
  tabIndex: { get() { const n = parseInt(this.getAttribute('tabindex'), 10); return Number.isFinite(n) ? n : FOCUSABLE.includes(this.tagName) || (['A', 'AREA'].includes(this.tagName) && this.hasAttribute('href')) ? 0 : -1; }, set(v) { this.setAttribute('tabindex', Math.trunc(v) || 0); } },
  popover: { get() { const v = this.getAttribute('popover'); return v === null ? null : v === '' || v.toLowerCase() === 'auto' ? 'auto' : v.toLowerCase() === 'hint' ? 'hint' : 'manual'; }, set(v) { v === null ? this.removeAttribute('popover') : this.setAttribute('popover', v); } },
});
faro.mixin(SVGElement.prototype, { ...focusing, get dataset() { return dataset(this); }, get ownerSVGElement() { return this.parentElement?.closest('svg') ?? null; }, get viewportElement() { return this.ownerSVGElement; } });
faro.properties(SVGElement.prototype, { style: inline, tabIndex: int('tabindex', -1) });
for (const name of ['role', 'ariaAtomic', 'ariaAutoComplete', 'ariaBrailleLabel', 'ariaBrailleRoleDescription', 'ariaBusy', 'ariaChecked', 'ariaColCount', 'ariaColIndex', 'ariaColIndexText', 'ariaColSpan', 'ariaCurrent', 'ariaDescription', 'ariaDisabled', 'ariaExpanded', 'ariaHasPopup', 'ariaHidden', 'ariaInvalid', 'ariaKeyShortcuts', 'ariaLabel', 'ariaLevel', 'ariaLive', 'ariaModal', 'ariaMultiLine', 'ariaMultiSelectable', 'ariaOrientation', 'ariaPlaceholder', 'ariaPosInSet', 'ariaPressed', 'ariaReadOnly', 'ariaRelevant', 'ariaRequired', 'ariaRoleDescription', 'ariaRowCount', 'ariaRowIndex', 'ariaRowIndexText', 'ariaRowSpan', 'ariaSelected', 'ariaSetSize', 'ariaSort', 'ariaValueMax', 'ariaValueMin', 'ariaValueNow', 'ariaValueText']) {
  const attribute = name === 'role' ? name : 'aria-' + name.slice(4).toLowerCase();
  faro.properties(Element.prototype, { [name]: { get() { return this.getAttribute(attribute); }, set(v) { v == null ? this.removeAttribute(attribute) : this.setAttribute(attribute, v); } } });
}

/** El texto tal como se lee en la pantalla: con los saltos que ponen los bloques y sin lo que no se ve. */
faro.innerText = (top) => {
  let out = '', pending = 0;
  const add = (s) => { if (!s) return; if (out && pending) out += '\n'.repeat(pending); pending = 0; out += s; };
  const visit = (node, style) => {
    if (node.nodeType === 3) {
      if (style.visibility !== 'visible') return;
      let s = node.data;
      if (!style.whiteSpaceCollapse.startsWith('preserve')) {
        let t = '', space = !out || pending > 0 || out.endsWith(' ') || out.endsWith('\n');
        for (const c of s) if (c === ' ' || c === '\n' || c === '\t' || c === '\r' || c === '\f') { if (!space) t += ' '; space = true; } else { t += c; space = false; }
        s = t;
      }
      const how = style.textTransform;
      add(how === 'uppercase' ? s.toUpperCase() : how === 'lowercase' ? s.toLowerCase() : s);
      return;
    }
    if (node.nodeType !== 1 || !faro.isRendered(node)) return;
    if (node.tagName === 'BR') { out += '\n'; return; }
    const s = getComputedStyle(node), isBlock = !s.display.startsWith('inline') && s.display !== 'contents' && s.display !== 'table-cell' && s.display !== 'table-row';
    const gap = isBlock ? (node.tagName === 'P' ? 2 : 1) : 0;
    const brk = (n) => { if (n) { while (out.endsWith(' ')) out = out.slice(0, -1); if (out) pending = Math.max(pending, n); } };
    if (node !== top) brk(gap);
    for (const child of node.childNodes) visit(child, s);
    if (s.display === 'table-cell' && node.nextElementSibling) out += '\t';
    if (s.display === 'table-row' && node.nextElementSibling) brk(1);
    if (node !== top) brk(gap);
  };
  visit(top, getComputedStyle(top));
  while (out.endsWith(' ')) out = out.slice(0, -1);
  return out;
};

class ElementInternals {
  #host; #value = null; #states = new Set();
  constructor(host) { this.#host = host; }
  get shadowRoot() { return faro.shadowRoot(this.#host); } get form() { return this.#host.closest('form'); } get states() { return this.#states; }
  setFormValue(v) { this.#value = v; faro.formValues.set(this.#host, v); } setValidity() {} checkValidity() { return true; } reportValidity() { return true; }
  get willValidate() { return true; } get validationMessage() { return ''; } get labels() { return []; }
}
faro.formValues = new WeakMap();
faro.expose(ElementInternals);

// ---------------------------------------------------------------------- cada etiqueta

const interfaces = {};
const html = (name, members = {}, Base = HTMLElement, ...methods) => {
  const c = { [name]: class extends Base {} }[name];
  faro.properties(c.prototype, members);
  for (const m of methods) faro.mixin(c.prototype, m);
  faro.expose(c);
  faro.register(name, c.prototype);
  return (interfaces[name] = c);
};
faro.html = html;
const svg = (name, Base = G.SVGGraphicsElement ?? SVGElement, methods = {}) => {
  const c = { [name]: class extends Base {} }[name];
  faro.mixin(c.prototype, methods);
  faro.expose(c);
  faro.register(name, c.prototype);
  return c;
};

for (const name of ['Div', 'Span', 'Heading', 'Paragraph', 'Pre', 'DList', 'UList', 'Menu', 'Head', 'Html', 'Picture', 'Unknown', 'HR', 'BR'])
  html(`HTML${name}Element`, { align: text('align') });
html('HTMLBodyElement', { bgColor: text('bgcolor'), text: text('text'), background: text('background') });
faro.handlers(HTMLBodyElement.prototype, faro.windowEvents, () => G);
html('HTMLOListElement', { start: int('start', 1), reversed: flag('reversed'), type: text('type') });
html('HTMLLIElement', { value: int('value'), type: text('type') });
html('HTMLQuoteElement', { cite: link('cite') });
html('HTMLModElement', { cite: link('cite'), dateTime: text('datetime') });
html('HTMLTimeElement', { dateTime: { get() { return this.getAttribute('datetime') ?? this.textContent; }, set(v) { this.setAttribute('datetime', v); } } });
html('HTMLDataElement', { value: text('value') });
html('HTMLBaseElement', { href: { get() { return faro.url(this.getAttribute('href') ?? '', faro.pageUrl())?.[0] ?? ''; }, set(v) { this.setAttribute('href', v); } }, target: text('target') });
html('HTMLMetaElement', { name: text('name'), content: text('content'), httpEquiv: text('http-equiv'), media: text('media') });
html('HTMLTitleElement', { text: { get() { return [...this.childNodes].filter((n) => n.nodeType === 3).map((n) => n.data).join(''); }, set(v) { this.textContent = v; } } });
html('HTMLFontElement', { color: text('color'), face: text('face'), size: text('size') });
html('HTMLMapElement', { name: text('name') });
html('HTMLParamElement', { name: text('name'), value: text('value') });
html('HTMLSourceElement', { src: link('src'), srcset: text('srcset'), sizes: text('sizes'), media: text('media'), type: text('type'), width: int('width'), height: int('height') });
html('HTMLSlotElement', { name: text('name') }, HTMLElement, {
  assignedNodes(o) { const own = faro.assigned(this); return !own.length && o?.flatten ? [...this.childNodes] : own; },
  assignedElements(o) { return this.assignedNodes(o).filter((n) => n.nodeType === 1); },
  assign(...nodes) { faro.assignSlot(this, nodes); },
});
/** Avisa a las ranuras que enseñan otra cosa, cuando acabe lo que está en marcha. */
faro.hook('slots', () => faro.queueMicrotask(() => { for (const slot of faro.changedSlots()) faro.fire(slot, 'slotchange', Event, { bubbles: true }); }));
faro.handlers(ShadowRoot.prototype, ['slotchange']);
html('HTMLTemplateElement', { content: { get() { return faro.templateContent(this); } } });

const anchor = {
  href: link('href'), target: text('target'), download: text('download'), ping: text('ping'), rel: text('rel'), hreflang: text('hreflang'), type: text('type'),
  referrerPolicy: text('referrerpolicy'),
  relList: { get() { return faro.tokens(this, 'rel'); }, set(v) { this.rel = v; } },
};
html('HTMLAnchorElement', { ...anchor, text: { get() { return this.textContent; }, set(v) { this.textContent = v; } }, name: text('name') }, HTMLElement, { toString() { return this.href; } });
html('HTMLAreaElement', { ...anchor, alt: text('alt'), coords: text('coords'), shape: text('shape') }, HTMLElement, { toString() { return this.href; } });
for (const c of [HTMLAnchorElement, HTMLAreaElement]) faro.urlParts(c.prototype, (e) => e.href, (e, v) => { e.href = v; });

const size = (name, at) => ({ get() { return faro.isRendered(this) ? Math.round(faro.rect(this)[at]) : parseInt(this.getAttribute(name), 10) || Math.round(faro.image(this)[at - 1]); }, set(v) { this.setAttribute(name, Math.trunc(v) || 0); } });
html('HTMLImageElement', {
  src: link('src'), srcset: text('srcset'), sizes: text('sizes'), alt: text('alt'), name: text('name'), useMap: text('usemap'), isMap: flag('ismap'),
  crossOrigin: { get() { const v = this.getAttribute('crossorigin'); return v === null ? null : v.toLowerCase() === 'use-credentials' ? 'use-credentials' : 'anonymous'; }, set(v) { v === null ? this.removeAttribute('crossorigin') : this.setAttribute('crossorigin', v); } },
  loading: choice('loading', ['lazy', 'eager'], 'eager'), decoding: choice('decoding', ['sync', 'async', 'auto'], 'auto'), fetchPriority: choice('fetchpriority', ['high', 'low', 'auto'], 'auto'), referrerPolicy: text('referrerpolicy'),
  width: size('width', 2), height: size('height', 3),
}, HTMLElement, {
  get naturalWidth() { return Math.round(faro.image(this)[1]); }, get naturalHeight() { return Math.round(faro.image(this)[2]); },
  get complete() { return !(this.hasAttribute('src') || this.hasAttribute('srcset')) || faro.image(this)[3]; }, get currentSrc() { return faro.image(this)[0]; },
  get x() { return faro.offset(this)[0]; }, get y() { return faro.offset(this)[1]; },
  decode() {
    return new Promise((ok, no) => {
      const end = () => (faro.image(this)[4] ? no(new DOMException('The source image cannot be decoded.', 'EncodingError')) : ok());
      if (this.complete) end(); else { this.addEventListener('load', end, { once: true }); this.addEventListener('error', end, { once: true }); }
    });
  },
});
G.Image = function Image(width, height) { const e = document.createElement('img'); if (width !== undefined) e.width = width; if (height !== undefined) e.height = height; return e; };
G.Image.prototype = HTMLImageElement.prototype;
html('HTMLScriptElement', {
  src: link('src'), type: text('type'), noModule: flag('nomodule'), defer: flag('defer'), charset: text('charset'), integrity: text('integrity'),
  async: { get() { return this.hasAttribute('async') || false; }, set(v) { this.toggleAttribute('async', !!v); faro.orderScript(this, !v); } },
  crossOrigin: { get() { return this.getAttribute('crossorigin'); }, set(v) { v === null ? this.removeAttribute('crossorigin') : this.setAttribute('crossorigin', v); } },
  referrerPolicy: text('referrerpolicy'), fetchPriority: choice('fetchpriority', ['high', 'low', 'auto'], 'auto'),
  text: { get() { return [...this.childNodes].filter((n) => n.nodeType === 3).map((n) => n.data).join(''); }, set(v) { this.textContent = v; } },
});
HTMLScriptElement.supports = (type) => ['classic', 'module', 'importmap'].includes(type);
html('HTMLIFrameElement', { frameBorder: text('frameborder'), scrolling: text('scrolling'), marginWidth: text('marginwidth'), marginHeight: text('marginheight'), align: text('align'), longDesc: link('longdesc'), src: link('src'), srcdoc: text('srcdoc'), name: text('name'), width: text('width'), height: text('height'), allow: text('allow'), allowFullscreen: flag('allowfullscreen'), loading: choice('loading', ['lazy', 'eager'], 'eager'), sandbox: { get() { return faro.tokens(this, 'sandbox'); }, set(v) { this.setAttribute('sandbox', v); } }, referrerPolicy: text('referrerpolicy') });
html('HTMLEmbedElement', { src: link('src'), type: text('type'), width: text('width'), height: text('height') });
html('HTMLObjectElement', { data: link('data'), type: text('type'), name: text('name'), width: text('width'), height: text('height') });

// Sin reproductor: se comporta como cuando no hay ningún formato que se entienda.
// Las pistas de texto existen aunque no haya vídeo que las lleve: los reproductores las preparan antes de saberlo.
html('HTMLMediaElement', { src: link('src'), autoplay: flag('autoplay'), loop: flag('loop'), controls: flag('controls'), preload: text('preload'), defaultMuted: flag('muted'), crossOrigin: { get() { const v = this.getAttribute('crossorigin'); return v === null ? null : v.toLowerCase() === 'use-credentials' ? 'use-credentials' : 'anonymous'; }, set(v) { v === null ? this.removeAttribute('crossorigin') : this.setAttribute('crossorigin', v); } } });
html('HTMLAudioElement', {}, HTMLMediaElement);
html('HTMLVideoElement', { width: int('width'), height: int('height'), poster: link('poster'), playsInline: flag('playsinline') }, HTMLMediaElement);

// ---------------------------------------------------------------------- tablas

const child = (e, tag) => [...e.children].find((c) => c.tagName === tag) ?? null;
const insert = (list, at, tag, parent, what) => {
  if (at < -1 || at > list.length) faro.fail('IndexSizeError', `Failed to execute '${what}': The index provided (${at}) is outside the range [-1, ${list.length}].`);
  const e = document.createElement(tag), next = at === -1 ? null : list[at] ?? null;
  (next?.parentNode ?? list[list.length - 1]?.parentNode ?? parent()).insertBefore(e, next);
  return e;
};
const drop = (list, at) => { if (at === -1) at = list.length - 1; if (at < -1 || at >= list.length) faro.fail('IndexSizeError', 'The index provided is outside the range.'); list[at]?.remove(); };
const part = (tag, before) => ({ get() { return child(this, tag); }, set(v) { child(this, tag)?.remove(); if (v) this.insertBefore(v, before(this)); } });
const first = (e) => e.firstChild, body = (e) => [...e.children].find((c) => !['CAPTION', 'COLGROUP', 'THEAD'].includes(c.tagName)) ?? null;
html('HTMLTableElement', { bgColor: text('bgcolor'), frame: text('frame'), rules: text('rules'), summary: text('summary'), caption: part('CAPTION', first), tHead: part('THEAD', body), tFoot: part('TFOOT', () => null), border: text('border'), width: text('width'), cellPadding: text('cellpadding'), cellSpacing: text('cellspacing'), align: text('align') }, HTMLElement, {
  get rows() { return faro.collection(this, 'rows'); }, get tBodies() { return faro.collection(this, 'bodies'); },
  createCaption() { return this.caption ?? (this.caption = document.createElement('caption')); }, deleteCaption() { this.caption?.remove(); },
  createTHead() { return this.tHead ?? (this.tHead = document.createElement('thead')); }, deleteTHead() { this.tHead?.remove(); },
  createTFoot() { return this.tFoot ?? (this.tFoot = document.createElement('tfoot')); }, deleteTFoot() { this.tFoot?.remove(); },
  createTBody() { const e = document.createElement('tbody'), all = this.tBodies; this.insertBefore(e, all[all.length - 1]?.nextSibling ?? null); return e; },
  insertRow(at = -1) { return insert(this.rows, at, 'tr', () => this.createTBody(), "insertRow' on 'HTMLTableElement"); }, deleteRow(at) { drop(this.rows, at); },
});
html('HTMLTableSectionElement', { align: text('align') }, HTMLElement, { get rows() { return faro.collection(this, 'rows'); }, insertRow(at = -1) { return insert(this.rows, at, 'tr', () => this, "insertRow' on 'HTMLTableSectionElement"); }, deleteRow(at) { drop(this.rows, at); } });
html('HTMLTableRowElement', { align: text('align'), vAlign: text('valign'), bgColor: text('bgcolor') }, HTMLElement, {
  get cells() { return faro.collection(this, 'cells'); }, get rowIndex() { const t = this.closest('table'); return t ? [...t.rows].indexOf(this) : -1; },
  get sectionRowIndex() { return [...(this.parentElement?.rows ?? [])].indexOf(this); },
  insertCell(at = -1) { return insert(this.cells, at, 'td', () => this, "insertCell' on 'HTMLTableRowElement"); }, deleteCell(at) { drop(this.cells, at); },
});
html('HTMLTableCellElement', { colSpan: int('colspan', 1, 1), rowSpan: int('rowspan', 1, 0), headers: text('headers'), scope: text('scope'), abbr: text('abbr'), align: text('align'), vAlign: text('valign'), width: text('width') }, HTMLElement, { get cellIndex() { return [...(this.parentElement?.cells ?? [])].indexOf(this); } });
html('HTMLTableColElement', { span: int('span', 1, 1), width: text('width') });
html('HTMLTableCaptionElement', { align: text('align') });

// ---------------------------------------------------------------------- abrir y cerrar

html('HTMLDetailsElement', { open: flag('open'), name: text('name') });
const top = [], returned = new WeakMap();
const showTop = () => faro.setTopLayer(top);
const shut = (e) => { const at = top.indexOf(e); if (at >= 0) { top.splice(at, 1); showTop(); } };
html('HTMLDialogElement', { open: flag('open'), closedBy: text('closedby') }, HTMLElement, {
  get returnValue() { return returned.get(this) ?? ''; }, set returnValue(v) { returned.set(this, String(v)); },
  show() { if (!this.open) { this.open = true; focusFirst(this); } },
  showModal() {
    if (this.open && top.includes(this)) return;
    if (this.open) faro.fail('InvalidStateError', "Failed to execute 'showModal' on 'HTMLDialogElement': The element already has an 'open' attribute, and therefore cannot be opened modally.");
    if (!this.isConnected) faro.fail('InvalidStateError', "Failed to execute 'showModal' on 'HTMLDialogElement': The element is not in a Document.");
    previous.set(this, faro.focused());
    this.open = true; top.push(this); showTop(); faro.setState(this, 'modal', true); focusFirst(this);
  },
  close(value) {
    if (!this.open) return;
    this.open = false; shut(this); faro.setState(this, 'modal', false);
    if (value !== undefined) this.returnValue = value;
    const old = previous.get(this); previous.delete(this);
    if (old?.isConnected) old.focus({ preventScroll: true });
    faro.queueTask(() => faro.fire(this, 'close'));
  },
  requestClose(value) { if (faro.fire(this, 'cancel', Event, { cancelable: true })) this.close(value); },
});
const previous = new WeakMap();
const focusFirst = (e) => { const to = e.querySelector('[autofocus]') ?? [...e.querySelectorAll('*')].find(faro.isFocusable); if (to) to.focus(); else faro.focus(null); };
faro.modal = () => top.findLast((e) => e.tagName === 'DIALOG') ?? null;
faro.togglePopover = (e, open) => {
  if (e.popover === null) faro.fail('NotSupportedError', "Not supported on elements that do not have a valid value for the 'popover' attribute.");
  if (e.matches(':popover-open') === open) return;
  const states = { oldState: open ? 'closed' : 'open', newState: open ? 'open' : 'closed' };
  if (!faro.fire(e, 'beforetoggle', G.ToggleEvent, { ...states, cancelable: open })) return;
  if (open) { if (e.popover === 'auto') for (const other of [...top]) if (other.popover === 'auto' && !other.contains(e)) faro.togglePopover(other, false); top.push(e); showTop(); } else shut(e);
  faro.setState(e, 'popover-open', open);
  faro.queueTask(() => faro.fire(e, 'toggle', G.ToggleEvent, states));
};
faro.popovers = () => top.filter((e) => e.popover === 'auto');

// ---------------------------------------------------------------------- SVG

// Lo que tiene cada una está en `svg.js`.
svg('SVGGraphicsElement', SVGElement);
svg('SVGGeometryElement', SVGGraphicsElement);
svg('SVGTextContentElement', SVGGraphicsElement);
svg('SVGTextPositioningElement', SVGTextContentElement);
svg('SVGTextPathElement', SVGTextContentElement);
for (const name of ['SVG', 'G', 'Use', 'Defs', 'Symbol', 'Image', 'A']) svg(`SVG${name}Element`, name === 'Symbol' ? SVGElement : SVGGraphicsElement);
for (const name of ['Text', 'TSpan']) svg(`SVG${name}Element`, SVGTextPositioningElement);
for (const name of ['Path', 'Rect', 'Circle', 'Ellipse', 'Line', 'Polyline', 'Polygon']) svg(`SVG${name}Element`, SVGGeometryElement);
for (const name of ['Style', 'Script', 'Title']) svg(`SVG${name}Element`, SVGElement);
faro.mixin(SVGSVGElement.prototype, { getElementById(id) { return this.querySelector('#' + CSS.escape(id)); } });
