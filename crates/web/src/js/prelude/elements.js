// Las interfaces de los elementos, y lo que comparten todos.
const G = globalThis, { text, flag, int, float, link, choice } = faro.reflect;

// ---------------------------------------------------------------------- Element: medidas, desplazamiento y foco

const SIDES = ['x', 'y', 'width', 'height'], rectBrand = 'DOMRect DOMRectReadOnly', pointBrand = 'DOMPoint DOMPointReadOnly';
/** Las cuatro medidas se guardan en el objeto, y las dan funciones de Rust: se leen sin parar. */
class DOMRectReadOnly {
  constructor(x = 0, y = 0, width = 0, height = 0) { faro.extend(this, 'DOMRectReadOnly', [+x, +y, +width, +height]); }
  static { faro.fields(this.prototype, 'DOMRectReadOnly', SIDES); faro.rectEdges(this.prototype); }
  toJSON() { const { x, y, width, height, top, right, bottom, left } = this; return { x, y, width, height, top, right, bottom, left }; }
  static fromRect(r = {}) { return new this(r.x, r.y, r.width, r.height); }
}
/** Las mismas que en la que no se puede cambiar, con cómo se escriben. */
const writable = (c, brand, names) => faro.slots(c.prototype, brand, 0, Object.fromEntries(names.map((name) => [name, (v) => +v])));
class DOMRect extends DOMRectReadOnly { constructor(x, y, width, height) { super(x, y, width, height); faro.extend(this, rectBrand, []); } }
writable(DOMRect, 'DOMRect', SIDES);
faro.register('DOMRect', DOMRect.prototype);
const listRects = faro.listing('DOMRectList');
class DOMPointReadOnly {
  constructor(x = 0, y = 0, z = 0, w = 1) { faro.extend(this, 'DOMPointReadOnly', [+x, +y, +z, +w]); }
  static { faro.fields(this.prototype, 'DOMPointReadOnly', ['x', 'y', 'z', 'w']); }
  static fromPoint(p = {}) { return new this(p.x, p.y, p.z, p.w); }
  toJSON() { return { x: this.x, y: this.y, z: this.z, w: this.w }; }
}
class DOMPoint extends DOMPointReadOnly { constructor(x, y, z, w) { super(x, y, z, w); faro.extend(this, pointBrand, []); } }
writable(DOMPoint, 'DOMPoint', ['x', 'y', 'z', 'w']);
faro.expose(DOMRectReadOnly, DOMRect, DOMPointReadOnly, DOMPoint);
/** Lo que se copia en los mensajes con sus datos y nada más. */
faro.shapes = { __proto__: null, DOMRect: DOMRect.prototype, DOMRectReadOnly: DOMRectReadOnly.prototype, DOMPoint: DOMPoint.prototype, DOMPointReadOnly: DOMPointReadOnly.prototype };
faro.rectList = (list) => { const out = []; for (let i = 0; i < list.length; i++) { const r = list[i]; out[i] = faro.record(DOMRect.prototype, rectBrand, r[0], r[1], r[2], r[3]); } return listRects(out); };

/** A quién hay que mover cuando se pide mover un elemento: el de fuera del todo mueve la ventana. */
const scroller = (e) => (e === document.documentElement && document.compatMode === 'CSS1Compat') || (e === document.body && document.compatMode !== 'CSS1Compat') ? document : e;
const number = (v) => (Number.isFinite(+v) ? +v : 0);
const BEHAVIORS = ['auto', 'instant', 'smooth'];
/** Lo que se pide con los argumentos de `scroll`, `scrollTo` y `scrollBy`: [x, y, cómo]. Un argumento solo tiene que ser un diccionario. */
const asked = (what, args, now) => {
  if (!args.length) return now;
  if (args.length > 1) return [args[0], args[1]];
  const [o] = args, fail = (why) => { throw new TypeError(`Failed to execute '${what}': ${why}`); };
  if (o !== undefined && o !== null && typeof o !== 'object' && typeof o !== 'function') fail("The value provided is not of type 'ScrollToOptions'.");
  const how = o?.behavior;
  if (how !== undefined && !BEHAVIORS.includes(String(how))) fail(`Failed to read the 'behavior' property from 'ScrollOptions': The provided value '${how}' is not a valid enum value of type ScrollBehavior.`);
  return [o?.left ?? now[0], o?.top ?? now[1], how === undefined ? how : String(how)];
};

// ---------------------------------------------------------------------- las promesas de lo que se manda desplazar

// Cada una espera a que lleguen los nodos que se han quedado moviéndose. Se cumple con `{ interrupted }`.
let jobs = [];
const arrivalOf = (nodes) => (nodes.length ? new Promise((done) => { jobs[jobs.length] = { left: nodes, isCut: false, done }; }) : Promise.resolve({ interrupted: false }));
/** Quita de lo que se espera lo que diga `isOver`, y cumple las que ya no esperan nada. */
const settleJobs = (isOver) => {
  const waiting = [];
  for (let i = 0; i < jobs.length; i++) {
    const job = jobs[i], left = [];
    for (let k = 0; k < job.left.length; k++) { const node = job.left[k]; if (!isOver(node, job)) left[left.length] = node; }
    job.left = left;
    if (left.length) waiting[waiting.length] = job; else job.done({ interrupted: job.isCut });
  }
  jobs = waiting;
};
/** Mandar otra cosa corta lo que iba de camino. */
const interrupt = (node) => { if (jobs.length) settleJobs((n, job) => n === node && (job.isCut = true)); };
// Han llegado unos; los que ya no se mueven sin haber llegado es que los ha parado algo.
faro.hook('glided', (arrived) => {
  if (!jobs.length) return;
  settleJobs((node, job) => { for (let i = 0; i < arrived.length; i++) if (arrived[i] === node) return true; if (faro.isGliding(node)) return false; return (job.isCut = true); });
});

/** Mueve lo de dentro de un elemento: poco a poco si lo pide `how` o, cuando no dice nada, `scroll-behavior`. Devuelve si se ha quedado moviéndose. */
const move = (e, x, y, how) => {
  interrupt(e);
  faro.scrollTo(e, x, y, how === 'smooth' || (how !== 'instant' && faro.scrollsSmoothly(e)));
  return faro.isGliding(e);
};
faro.scrolling = (find) => {
  const go = (what, self, args, isBy) => {
    try {
      const e = find(self), now = faro.scrollOf(e), [x, y, how] = asked(what, args, isBy ? [0, 0] : now);
      return arrivalOf(move(e, (isBy ? now[0] : 0) + number(x), (isBy ? now[1] : 0) + number(y), how) ? [e] : []);
    } catch (error) { return Promise.reject(error); }
  };
  return {
    scroll(...args) { return go("scroll' on 'Element", this, args, false); },
    scrollTo(...args) { return go("scrollTo' on 'Element", this, args, false); },
    scrollBy(...args) { return go("scrollBy' on 'Element", this, args, true); },
  };
};
/** `scrollIntoView`: puede mover varias cajas, y la promesa espera a todas las de este documento. */
const reveal = (e, ...how) => { const nodes = faro.reveal(e, ...how) ?? []; for (let i = 0; i < nodes.length; i++) interrupt(nodes[i]); return arrivalOf(nodes); };
const PLACES = ['start', 'center', 'end', 'nearest'];
/** Lo que se le dice a `scrollIntoView`: dónde, cómo y si solo cuenta la caja más cercana. */
const wanted = (o) => {
  const one = (name, type, all, other) => { const v = o[name]; if (v === undefined) return other; if (!all.includes(String(v))) throw new TypeError(`Failed to execute 'scrollIntoView' on 'Element': Failed to read the '${name}' property from 'ScrollIntoViewOptions': The provided value '${v}' is not a valid enum value of type ${type}.`); return String(v); };
  const how = one('behavior', 'ScrollBehavior', ['auto', 'instant', 'smooth'], 'auto'), block = one('block', 'ScrollLogicalPosition', PLACES, 'start'), container = one('container', 'ScrollIntoViewContainer', ['all', 'nearest'], 'all');
  return [one('inline', 'ScrollLogicalPosition', PLACES, 'nearest'), block, how === 'auto' ? undefined : how === 'smooth', container === 'nearest'];
};
faro.mixin(Element.prototype, {
  ...faro.scrolling(scroller),
  getBoundingClientRect() { return faro.box(this); },
  getClientRects() { return faro.rectList(faro.rects(this)); },
  get clientLeft() { return faro.client(this)[0]; }, get clientTop() { return faro.client(this)[1]; },
  get clientWidth() { return faro.client(this)[2]; }, get clientHeight() { return faro.client(this)[3]; },
  get scrollWidth() { return faro.scrollSize(this)[0]; }, get scrollHeight() { return faro.scrollSize(this)[1]; },
  get scrollLeft() { return faro.scrollOf(scroller(this))[0]; }, set scrollLeft(v) { const e = scroller(this); move(e, number(v), faro.scrollOf(e)[1]); },
  get scrollTop() { return faro.scrollOf(scroller(this))[1]; }, set scrollTop(v) { const e = scroller(this); move(e, faro.scrollOf(e)[0], number(v)); },
  scrollIntoView(how = true) {
    if (typeof how !== 'object') return reveal(this, 'nearest', how ? 'start' : 'end');
    // Como el resto de lo que contesta con una promesa, no lanza: la rechaza.
    try { return reveal(this, ...wanted(how ?? {})); } catch (e) { return Promise.reject(e); }
  },
  scrollIntoViewIfNeeded(isCentered = true) { const how = isCentered ? 'needed' : 'nearest'; faro.reveal(this, how, how); },
  checkVisibility(o = {}) {
    if (!faro.isRendered(this)) return false;
    const s = getComputedStyle(this);
    return !((o.checkVisibilityCSS || o.visibilityProperty) && s.visibility !== 'visible') && !((o.checkOpacity || o.opacityProperty) && s.opacity === '0');
  },
  setPointerCapture(id) { faro.captured = this; }, releasePointerCapture(id) { if (faro.captured === this) faro.captured = null; }, hasPointerCapture(id) { return faro.captured === this; },
  computedStyleMap() { const s = getComputedStyle(this); return { get: (n) => s.getPropertyValue(n) }; },
});
faro.mixin(ShadowRoot.prototype, {
  get activeElement() { return faro.activeIn(this); },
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
const maps = new WeakMap(), { get: attributes } = Object.getOwnPropertyDescriptor(Element.prototype, 'attributes');
faro.properties(Element.prototype, { attributes: { get() { let own = maps.get(this); if (!own) maps.set(this, own = attributes.call(this)); return own; } } });
const styles = new WeakMap();
const inline = { get() { if (!styles.has(this)) styles.set(this, faro.inlineStyle(this)); return styles.get(this); }, set(v) { this.style.cssText = v; } };

// ---------------------------------------------------------------------- foco

const FOCUSABLE = ['BUTTON', 'INPUT', 'SELECT', 'TEXTAREA', 'IFRAME'];
/** El `<summary>` que abre y cierra un `<details>`. */
faro.isSummary = (e) => e?.tagName === 'SUMMARY' && e.parentElement?.tagName === 'DETAILS' && [...e.parentElement.children].find((c) => c.tagName === 'SUMMARY') === e;
const isDisabled = (e) => ['BUTTON', 'INPUT', 'SELECT', 'TEXTAREA', 'FIELDSET'].includes(e.tagName) && e.matches(':disabled');
faro.isFocusable = (e) => faro.isElement(e) && e.isConnected && !isDisabled(e) && !e.closest('[inert]') && faro.isShown(e)
  && (e.hasAttribute('tabindex') || (FOCUSABLE.includes(e.tagName) && e.type !== 'hidden') || ((e.tagName === 'A' || e.tagName === 'AREA') && e.hasAttribute('href') && !e.isContentEditable) || faro.isSummary(e) || (e.isContentEditable && !e.parentElement?.isContentEditable));
/**
 * Quién se queda con el foco que se le da a `e`, o `null`. Un componente con `delegatesFocus` no lo coge él: es para lo que ya lo tenga dentro, o para lo primero que lo admita.
 */
faro.focusTarget = (e) => {
  const root = faro.shadowRoot(e);
  if (!root?.delegatesFocus) return faro.isFocusable(e) ? e : null;
  for (let at = faro.focused(); at; at = faro.isShadow(at.getRootNode()) ? at.getRootNode().host : null) if (e.contains(at)) return faro.focused();
  return faro.firstTarget(root);
};
/** El primero que puede recibir el foco en un componente o en un diálogo. Va antes quien lo pide con `autofocus`. */
faro.firstTarget = (root) => {
  for (const list of [root.querySelectorAll('[autofocus]'), root.querySelectorAll('*')]) for (const e of list) { const to = faro.focusTarget(e); if (to) return to; }
  return null;
};
let left = null;
/** De dónde sale el tabulador si nadie tiene el foco: de lo último que lo tuvo, de donde se ha pulsado o de donde ha llevado un enlace a la propia página. */
faro.setTabStart = (e) => { left = new WeakRef(e); };
faro.tabStart = () => { const e = faro.focused() ?? left?.deref(); return e?.isConnected ? e : null; };
let isByMouse = false;
/** La persona ha tocado el ratón o el teclado. De eso depende que se vea el borde del foco cuando lo mueve un programa; si no ha tocado nada, se ve. */
faro.setHand = (isMouse) => {
  if (isMouse === isByMouse) return;
  isByMouse = isMouse;
  const e = faro.focused();
  if (e && !isMouse) faro.setState(e, 'focus-visible', true);
};
/** Da el foco a `e`, o se lo quita a quien lo tenga. Mientras se entera el de antes no lo tiene nadie, y si él se lo da a otro, ahí se queda. */
faro.focus = (e, byKeyboard = false) => {
  const old = faro.focused(), { FocusEvent } = faro.Events;
  if (e === old) return;
  if (old) {
    // Lo que se estuviera componiendo se queda como está antes de irse.
    faro.settle?.(old);
    faro.setFocused(null, false, e);
    faro.controls?.focused(null, old);
    faro.leaving?.(old);
    if (valueWhenFocused.has(old) && valueWhenFocused.get(old) !== old.value) faro.fire(old, 'change', Event, { bubbles: true });
    faro.fire(old, 'blur', FocusEvent, { relatedTarget: e, composed: true });
    if (e && faro.focused()) { faro.missFocus(e); e = null; }
    faro.fire(old, 'focusout', FocusEvent, { relatedTarget: e, bubbles: true, composed: true });
  }
  if (!e) return;
  if (old && (faro.focused() || !faro.isFocusable(e))) { faro.missFocus(e); return; }
  faro.setTabStart(e);
  faro.setFocused(e, byKeyboard || !isByMouse || e.isContentEditable);
  faro.controls?.focused(e, null, byKeyboard === 'back' ? 'last' : 'first');
  if (faro.isTextField(e)) valueWhenFocused.set(e, e.value);
  // Quien escucha ya encuentra el cursor en su sitio.
  faro.entering?.(e);
  faro.fire(e, 'focus', FocusEvent, { relatedTarget: old, composed: true });
  if (faro.focused() === e) faro.fire(e, 'focusin', FocusEvent, { relatedTarget: old, bubbles: true, composed: true });
};
/** Se va de la página quien lo tenía. Chromium lo cuenta como si lo soltara; Safari y Firefox no dicen nada. */
faro.hook('focusLost', () => faro.focus(null));
/** Puede que lo hayan escondido o desactivado: entonces deja de tenerlo, y el teclado vuelve a la página. */
faro.hook('focusDoubted', () => { if (!faro.isFocusable(faro.focused())) faro.focus(null); });
const valueWhenFocused = new WeakMap();
/** Ya se ha contado que un campo ha cambiado: al irse de él no hay que repetirlo. */
faro.noteValue = (e) => { if (valueWhenFocused.has(e)) valueWhenFocused.set(e, e.value); };
faro.activeIn = (root) => {
  let e = faro.focused();
  while (e && e.getRootNode() !== root) { const top = e.getRootNode(); e = faro.isShadow(top) ? top.host : null; }
  return e;
};
const focusing = {
  focus(o) { const e = faro.focusTarget(this); if (!e || e === faro.focused()) return; faro.focus(e); if (!o?.preventScroll) faro.reveal(e, 'needed', 'needed'); },
  blur() { if (faro.activeIn(this.getRootNode()) === this) faro.focus(null); },
};

// ---------------------------------------------------------------------- HTMLElement

const EDITABLE = ['true', 'false', 'plaintext-only', 'inherit'];
faro.mixin(HTMLElement.prototype, {
  ...focusing,
  click() {
    if (isDisabled(this)) return;
    faro.dispatch(this, new faro.Events.PointerEvent('click', { bubbles: true, cancelable: true, composed: true, view: faro.view(), detail: 0, pointerId: -1 }));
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
  showPopover(options) { faro.togglePopover(this, true, options?.source); }, hidePopover() { faro.togglePopover(this, false); },
  togglePopover(options) {
    const open = this.matches(':popover-open'), force = options && typeof options === 'object' ? options.force : options;
    if ((force ?? !open) !== open) faro.togglePopover(this, !open, options?.source);
    return this.matches(':popover-open');
  },
});
faro.properties(HTMLElement.prototype, {
  style: inline, title: text('title'), lang: text('lang'), accessKey: text('accesskey'), nonce: text('nonce'),
  dir: choice('dir', ['ltr', 'rtl', 'auto']), hidden: { get() { const v = this.getAttribute('hidden'); return v === null ? false : v.toLowerCase() === 'until-found' ? 'until-found' : true; }, set(v) { if (!v) this.removeAttribute('hidden'); else this.setAttribute('hidden', String(v).toLowerCase() === 'until-found' ? 'until-found' : ''); } }, inert: flag('inert'), autofocus: flag('autofocus'),
  translate: { get() { return this.closest('[translate]')?.getAttribute('translate') !== 'no'; }, set(v) { this.setAttribute('translate', v ? 'yes' : 'no'); } },
  spellcheck: { get() { return this.getAttribute('spellcheck') !== 'false'; }, set(v) { this.setAttribute('spellcheck', !!v); } },
  draggable: { get() { return this.getAttribute('draggable') === 'true' || (!this.hasAttribute('draggable') && (this.tagName === 'IMG' || (this.tagName === 'A' && this.hasAttribute('href')))); }, set(v) { this.setAttribute('draggable', !!v); } },
  contentEditable: choice('contenteditable', EDITABLE, 'inherit'), enterKeyHint: text('enterkeyhint'), inputMode: text('inputmode'), autocapitalize: text('autocapitalize'),
  tabIndex: { get() { const n = parseInt(this.getAttribute('tabindex'), 10); return Number.isFinite(n) ? n : FOCUSABLE.includes(this.tagName) || faro.isSummary(this) || (['A', 'AREA'].includes(this.tagName) && this.hasAttribute('href')) ? 0 : -1; }, set(v) { this.setAttribute('tabindex', Math.trunc(v) || 0); } },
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
faro.handlers(HTMLBodyElement.prototype, faro.windowEvents, true);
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
// Las áreas de un mapa, que son siempre la misma colección.
const areas = new WeakMap();
html('HTMLMapElement', { name: text('name') }, HTMLElement, { get areas() { return areas.get(this) ?? areas.set(this, this.getElementsByTagName('area')).get(this); } });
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
  relList: { get() { return faro.tokens(this, 'rel', 'noopener noreferrer opener'); }, set(v) { this.rel = v; } },
};
html('HTMLAnchorElement', { ...anchor, text: { get() { return this.textContent; }, set(v) { this.textContent = v; } }, name: text('name') }, HTMLElement, { toString() { return this.href; } });
html('HTMLAreaElement', { ...anchor, alt: text('alt'), coords: text('coords'), shape: text('shape') }, HTMLElement, { toString() { return this.href; } });
for (const c of [HTMLAnchorElement, HTMLAreaElement]) faro.urlParts(c.prototype, (e) => e.href, (e, v) => { e.href = v; });

const size = (name, at) => ({ get() { return faro.isRendered(this) ? Math.round(faro.rect(this)[at] / faro.zoomOf(this)) : parseInt(this.getAttribute(name), 10) || Math.round(faro.image(this)[at - 1]); }, set(v) { this.setAttribute(name, Math.trunc(v) || 0); } });
html('HTMLImageElement', {
  src: link('src'), srcset: text('srcset'), sizes: text('sizes'), alt: text('alt'), name: text('name'), useMap: text('usemap'), isMap: flag('ismap'),
  crossOrigin: { get() { const v = this.getAttribute('crossorigin'); return v === null ? null : v.toLowerCase() === 'use-credentials' ? 'use-credentials' : 'anonymous'; }, set(v) { v === null ? this.removeAttribute('crossorigin') : this.setAttribute('crossorigin', v); } },
  loading: choice('loading', ['lazy', 'eager'], 'eager'), decoding: choice('decoding', ['sync', 'async', 'auto'], 'auto'), fetchPriority: choice('fetchpriority', ['high', 'low', 'auto'], 'auto'), referrerPolicy: text('referrerpolicy'),
  width: size('width', 2), height: size('height', 3),
}, HTMLElement, {
  get naturalWidth() { return Math.round(faro.image(this)[1]); }, get naturalHeight() { return Math.round(faro.image(this)[2]); },
  get complete() { return !(this.hasAttribute('src') || this.hasAttribute('srcset')) || faro.image(this)[3]; }, get currentSrc() { return faro.image(this)[0]; },
  get x() { return faro.offsetOnScreen(this)[0]; }, get y() { return faro.offsetOnScreen(this)[1]; },
  decode() {
    return new Promise((ok, no) => {
      const end = () => (faro.image(this)[4] ? no(new DOMException('The source image cannot be decoded.', 'EncodingError')) : ok());
      if (this.complete) end(); else { this.addEventListener('load', end, { once: true }); this.addEventListener('error', end, { once: true }); }
    });
  },
});
G.Image = function Image(width, height) { const e = document.createElement('img'); if (width !== undefined) e.width = width; if (height !== undefined) e.height = height; return e; };
G.Image.prototype = HTMLImageElement.prototype;
// `blocking="render"` se lee y se escribe, pero no cambia cuándo se pinta: `supports` dice que no.
const blockings = new WeakMap();
faro.blocking = {
  get() { return blockings.get(this) ?? blockings.set(this, faro.tokens(this, 'blocking', '')).get(this); },
  set(v) { this.setAttribute('blocking', v); },
};
html('HTMLScriptElement', {
  blocking: faro.blocking,
  src: link('src'), type: text('type'), noModule: flag('nomodule'), defer: flag('defer'), charset: text('charset'), integrity: text('integrity'),
  async: { get() { return faro.isAsync(this); }, set(v) { faro.unforceAsync(this); this.toggleAttribute('async', !!v); } },
  crossOrigin: { get() { return this.getAttribute('crossorigin'); }, set(v) { v === null ? this.removeAttribute('crossorigin') : this.setAttribute('crossorigin', v); } },
  referrerPolicy: text('referrerpolicy'), fetchPriority: choice('fetchpriority', ['high', 'low', 'auto'], 'auto'),
  text: { get() { return [...this.childNodes].filter((n) => n.nodeType === 3).map((n) => n.data).join(''); }, set(v) { this.textContent = v; } },
});
HTMLScriptElement.supports = (type) => ['classic', 'module', 'importmap'].includes(type);
html('HTMLIFrameElement', { frameBorder: text('frameborder'), scrolling: text('scrolling'), marginWidth: text('marginwidth'), marginHeight: text('marginheight'), align: text('align'), longDesc: link('longdesc'), src: link('src'), srcdoc: text('srcdoc'), name: text('name'), width: text('width'), height: text('height'), allow: text('allow'), allowFullscreen: flag('allowfullscreen'), loading: choice('loading', ['lazy', 'eager'], 'eager'), sandbox: { get() { return faro.tokens(this, 'sandbox', 'allow-downloads allow-forms allow-modals allow-popups allow-same-origin allow-scripts allow-top-navigation allow-top-navigation-by-user-activation'); }, set(v) { this.setAttribute('sandbox', v); } }, referrerPolicy: text('referrerpolicy') });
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
/** Pone un elemento por encima de todo lo demás, y lo quita. */
faro.raise = (e) => { const at = top.indexOf(e); if (at >= 0) top.splice(at, 1); top.push(e); showTop(); };
faro.lower = shut;
/** Lo que se quita de la página deja de estar por encima, sin avisar. */
faro.hook('topRemoved', (e) => { faro.screenLost(e); shut(e); faro.setState(e, 'modal', false); faro.setState(e, 'popover-open', false); faro.setOpener(e, null); });
html('HTMLDialogElement', { open: flag('open'), closedBy: text('closedby') }, HTMLElement, {
  get returnValue() { return returned.get(this) ?? ''; }, set returnValue(v) { returned.set(this, String(v)); },
  show() { if (!this.open) { this.open = true; focusFirst(this); } },
  showModal() {
    if (this.open && top.includes(this)) return;
    if (this.open) faro.fail('InvalidStateError', "Failed to execute 'showModal' on 'HTMLDialogElement': The element already has an 'open' attribute, and therefore cannot be opened modally.");
    if (!this.isConnected) faro.fail('InvalidStateError', "Failed to execute 'showModal' on 'HTMLDialogElement': The element is not in a Document.");
    const old = faro.focused(); if (old) previous.set(this, new WeakRef(old));
    this.open = true; top.push(this); showTop(); faro.setState(this, 'modal', true); focusFirst(this);
  },
  close(value) {
    if (!this.open) return;
    this.open = false; shut(this); faro.setState(this, 'modal', false);
    if (value !== undefined) this.returnValue = value;
    const old = previous.get(this)?.deref(); previous.delete(this);
    if (old?.isConnected) old.focus({ preventScroll: true });
    faro.queueTask(() => faro.fire(this, 'close'));
  },
  requestClose(value) { if (faro.fire(this, 'cancel', Event, { cancelable: true })) this.close(value); },
});
const previous = new WeakMap();
const focusFirst = (e) => { const to = faro.firstTarget(e); if (to) to.focus(); else faro.focus(null); };
faro.modal = () => top.findLast((e) => e.tagName === 'DIALOG') ?? null;
/** `source` es lo que lo ha abierto, si se sabe: a eso se ancla. */
faro.togglePopover = (e, open, source = null) => {
  if (e.popover === null) faro.fail('NotSupportedError', "Not supported on elements that do not have a valid value for the 'popover' attribute.");
  if (e.matches(':popover-open') === open) return;
  const states = { oldState: open ? 'closed' : 'open', newState: open ? 'open' : 'closed', source };
  if (!faro.fire(e, 'beforetoggle', faro.Events.ToggleEvent, { ...states, cancelable: open })) return;
  if (open) { if (e.popover === 'auto') for (const other of [...top]) if (other.popover === 'auto' && !other.contains(e)) faro.togglePopover(other, false); top.push(e); showTop(); } else shut(e);
  faro.setOpener(e, open ? source : null);
  faro.setState(e, 'popover-open', open);
  faro.queueTask(() => faro.fire(e, 'toggle', faro.Events.ToggleEvent, states));
};
faro.popovers = () => top.filter((e) => e.popover === 'auto');

// ---------------------------------------------------------------------- SVG

// Lo que tiene cada una está en `svg.js`.
svg('SVGGraphicsElement', SVGElement);
svg('SVGGeometryElement', SVGGraphicsElement);
svg('SVGTextContentElement', SVGGraphicsElement);
svg('SVGTextPositioningElement', SVGTextContentElement);
svg('SVGTextPathElement', SVGTextContentElement);
for (const name of ['SVG', 'G', 'Use', 'Defs', 'Symbol', 'Image', 'A']) svg(`SVG${name}Element`, SVGGraphicsElement);
for (const name of ['Text', 'TSpan']) svg(`SVG${name}Element`, SVGTextPositioningElement);
for (const name of ['Path', 'Rect', 'Circle', 'Ellipse', 'Line', 'Polyline', 'Polygon']) svg(`SVG${name}Element`, SVGGeometryElement);
for (const name of ['Style', 'Script', 'Title']) svg(`SVG${name}Element`, SVGElement);
faro.mixin(SVGSVGElement.prototype, { getElementById(id) { return this.querySelector('#' + CSS.escape(id)); } });
