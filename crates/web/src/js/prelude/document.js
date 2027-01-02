// `document`: lo que no es el árbol. También los rangos, los recorridos, cómo siguen al documento y los elementos que define la página.
const G = globalThis, { expose } = faro, document = faro.documentNode();
Object.defineProperty(G, 'document', { value: document, enumerable: true, configurable: faro.isWorker() });
// Lo ve quien pregunta cómo es esa propiedad.
faro.hook('document', Object.getOwnPropertyDescriptor({ get document() { return faro.documentOf(this); } }, 'document').get);

// ---------------------------------------------------------------------- Document

const onlyHtml = (d, what) => { if (d.contentType !== 'text/html') faro.fail('InvalidStateError', `Failed to execute '${what}' on 'Document': Only HTML documents support ${what}().`); };
/** Escribe en la página o en un documento sin ventana: las librerías analizan así lo que aún no quieren que cuente. */
const writeTo = (d, text) => { if (d === document) faro.write(text); else { onlyHtml(d, 'write'); faro.writeApart(d, text); } };
const first = (d, tag) => d.getElementsByTagName(tag)[0] ?? null;
const changeBody = (d, e) => {
  const what = "Failed to set the 'body' property on 'Document': ", wrong = (why) => faro.fail('HierarchyRequestError', what + why);
  if (e != null && !(faro.isElement(e) && e.namespaceURI === 'http://www.w3.org/1999/xhtml')) throw new TypeError(what + "Failed to convert value to 'HTMLElement'.");
  if (e == null) wrong('The 1st argument provided is either null, or an invalid HTMLElement object.');
  if (e.localName !== 'body' && e.localName !== 'frameset') wrong(`The new body element is of type '${e.tagName}'. It must be either a 'BODY' or 'FRAMESET' element.`);
  const old = faro.body(d), root = d.documentElement;
  if (!root) wrong('No document element exists.');
  if (old !== e) old ? old.replaceWith(e) : root.append(e);
};
/** Los nombres que admite `createEvent` (DOM §4.5). `TouchEvent` no: Chromium lo rechaza donde no hay pantalla táctil. */
const EVENT_NAMES = { __proto__: null };
for (const [name, also = []] of [['BeforeUnloadEvent'], ['CompositionEvent', ['textevent']], ['CustomEvent'], ['DeviceMotionEvent'], ['DeviceOrientationEvent'], ['DragEvent'], ['Event', ['events', 'htmlevents', 'svgevents']], ['FocusEvent'], ['HashChangeEvent'], ['KeyboardEvent', ['keyboardevents']], ['MessageEvent'], ['MouseEvent', ['mouseevents']], ['StorageEvent'], ['UIEvent', ['uievents']]]) for (const other of [name.toLowerCase(), ...also]) EVENT_NAMES[other] = name;
faro.mixin(Document.prototype, {
  get body() { return faro.body(this); }, set body(e) { changeBody(this, e); },
  get title() { return (first(this, 'title')?.textContent ?? '').split('\n').join(' ').split('\t').join(' ').split(' ').filter(Boolean).join(' '); },
  set title(v) { let e = first(this, 'title'); if (!e) { e = this.createElement('title'); this.head?.append(e); } e.textContent = v; },
  get URL() { return this === document ? faro.pageUrl() : 'about:blank'; }, get documentURI() { return this.URL; }, get domain() { return this === document ? location.hostname : ''; }, get referrer() { return ''; },
  get location() { return this === document ? G.location : null; }, set location(v) { if (this === document) G.location.href = v; }, get defaultView() { return this === document && !faro.isClosed() ? faro.view() : null; },
  get readyState() { return this === document ? faro.readyState() : faro.isOpenApart(this) ? 'loading' : 'complete'; }, get currentScript() { return faro.currentScript(); },
  get characterSet() { return 'UTF-8'; }, get charset() { return 'UTF-8'; }, get inputEncoding() { return 'UTF-8'; }, get lastModified() { const d = new Date(), p = (n) => String(n).padStart(2, '0'); return `${p(d.getMonth() + 1)}/${p(d.getDate())}/${d.getFullYear()} ${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`; },
  get hidden() { return faro.isHidden(); }, get visibilityState() { return faro.isHidden() ? 'hidden' : 'visible'; }, hasFocus() { return faro.hasFocus(); }, get designMode() { return 'off'; }, set designMode(v) {}, get dir() { return this.documentElement?.dir ?? ''; }, set dir(v) { this.documentElement.dir = v; },
  get images() { return faro.collection(this, 'images'); }, get forms() { return faro.collection(this, 'forms'); }, get links() { return faro.collection(this, 'links'); }, get scripts() { return faro.collection(this, 'scripts'); }, get embeds() { return faro.collection(this, 'none'); }, get plugins() { return this.embeds; },
  getElementsByName(n) { return this.querySelectorAll(`[name="${CSS.escape(n)}"]`); },
  get activeElement() { return faro.activeIn(this) ?? this.body; }, get scrollingElement() { return this.compatMode === 'CSS1Compat' ? this.documentElement : this.body; }, get pointerLockElement() { return null; },
  get styleSheets() { return faro.sheetList(this); }, get adoptedStyleSheets() { return faro.adoptedSheets(this); }, set adoptedStyleSheets(v) { faro.adoptedSheets(this, v); },
  get cookie() { if (this !== document) return ''; if (faro.forbids('origin')) faro.fail('SecurityError', "Failed to read the 'cookie' property from 'Document': The document is sandboxed and lacks the 'allow-same-origin' flag."); return faro.cookies(); },
  set cookie(v) { if (this !== document) return; if (faro.forbids('origin')) faro.fail('SecurityError', "Failed to set the 'cookie' property on 'Document': The document is sandboxed and lacks the 'allow-same-origin' flag."); faro.setCookie(String(v)); },
  get implementation() { return implementation; }, get fonts() { return faro.fonts; },
  elementFromPoint(x, y) { return this.elementsFromPoint(x, y)[0] ?? null; }, elementsFromPoint(x, y) { return faro.hit(+x, +y).map((e) => { while (faro.isShadow(e.getRootNode())) e = e.getRootNode().host; return e; }).filter((e, i, all) => all.indexOf(e) === i); },
  createEvent(name) { const c = faro.Events[EVENT_NAMES[String(name).toLowerCase()]]; return c ? new c('') : faro.fail('NotSupportedError', `Failed to execute 'createEvent' on 'Document': The provided event type ('${name}') is invalid.`); },
  createRange() { return new Range(); }, createTreeWalker(root, show, filter) { return new TreeWalker(root, show, filter); }, createNodeIterator(root, show, filter) { return new NodeIterator(root, show, filter); },
  getSelection() { return selection; }, startViewTransition(f) { const done = Promise.resolve(f?.()); return { ready: done, finished: done, updateCallbackDone: done, skipTransition() {} }; },
  write(...parts) { writeTo(this, parts.join('')); }, writeln(...parts) { writeTo(this, parts.join('') + '\n'); },
  open(url, name) {
    if (arguments.length > 2) { if (this === document) return G.open(url, name); faro.fail('InvalidAccessError', "Failed to execute 'open' on 'Document': The document has no window associated."); }
    if (this === document) faro.openDocument(); else { onlyHtml(this, 'open'); faro.openApart(this); }
    return this;
  },
  close() { if (this === document) faro.closeDocument(); else { onlyHtml(this, 'close'); faro.closeApart(this); } },
  get anchors() { return this.querySelectorAll('a[name]'); }, get applets() { return faro.collection(this, 'none'); }, get rootElement() { const e = this.documentElement; return e?.localName === 'svg' ? e : null; },
  get wasDiscarded() { return false; }, get prerendering() { return false; }, get webkitHidden() { return this.hidden; }, get webkitVisibilityState() { return this.visibilityState; },
  hasStorageAccess() { return Promise.resolve(!faro.forbids('origin')); }, requestStorageAccess() { return faro.forbids('origin') ? Promise.reject(new DOMException('requestStorageAccess not allowed', 'NotAllowedError')) : Promise.resolve(); },
  createAttributeNS(ns, name) { const e = this.createElementNS('http://www.w3.org/1999/xhtml', 'x'); e.setAttributeNS(ns, name, ''); const a = e.attributes[0]; e.removeAttributeNode(a); return a; }, clear() {}, captureEvents() {}, releaseEvents() {},
  caretRangeFromPoint(x = 0, y = 0) { const spot = faro.textAt(+x, +y); if (!spot) return null; const r = this.createRange(); r.setStart(...spot); r.collapse(true); return r; },
  caretPositionFromPoint(x, y) { const spot = faro.textAt(+x, +y); if (!spot) return null; const [offsetNode, offset] = spot, p = Object.create(CaretPosition.prototype); carets.set(p, [offsetNode, offset]); return p; },
  createProcessingInstruction() { faro.fail('NotSupportedError', 'No disponible'); }, createCDATASection() { faro.fail('NotSupportedError', "Failed to execute 'createCDATASection' on 'Document': This operation is not supported for HTML documents."); },
});
const carets = new WeakMap();
class CaretPosition { constructor() { throw new TypeError("Failed to construct 'CaretPosition': Illegal constructor"); } get offsetNode() { return carets.get(this)[0]; } get offset() { return carets.get(this)[1]; } getClientRect() { const [n, i] = carets.get(this), r = document.createRange(); r.setStart(n, i); return r.getBoundingClientRect(); } }
expose(CaretPosition);
const implementation = {
  createHTMLDocument(title) { const d = faro.parseHtml(title === undefined ? '<!DOCTYPE html>' : '<!DOCTYPE html><title></title>'); if (title !== undefined) d.title = title; return d; },
  createDocument(ns, name, doctype = null) { const d = faro.createDocument(false); if (doctype) d.append(doctype); if (name) d.append(d.createElementNS(ns, name)); return d; },
  createDocumentType: (name, id, system) => faro.createDoctype(name, id, system), hasFeature: () => true,
};
class DOMParser {
  parseFromString(s, type) {
    if (type === 'text/html') return faro.parseHtml(String(s));
    if (!['text/xml', 'application/xml', 'application/xhtml+xml', 'image/svg+xml'].includes(type)) throw new TypeError(`Failed to execute 'parseFromString' on 'DOMParser': The provided value '${type}' is not a valid enum value of type SupportedType.`);
    const d = faro.parseXml(String(s));
    if (typeof d !== 'string') return d;
    const bad = faro.createDocument(false), e = bad.createElementNS('http://www.mozilla.org/newlayout/xml/parsererror.xml', 'parsererror'); e.textContent = d; bad.append(e); return bad;
  }
}
class XMLSerializer { serializeToString(n) { return faro.serializeXml(n); } }
expose(DOMParser, XMLSerializer);
faro.mixin(Document, { parseHTMLUnsafe(html) { return faro.parseHtml(String(html), true); } });
faro.mixin(Node.prototype, {
  lookupPrefix(ns) { for (let e = this.nodeType === 1 ? this : this.parentElement; e; e = e.parentElement) if (e.namespaceURI === ns && e.prefix) return e.prefix; return null; },
});

// ---------------------------------------------------------------------- lo que sigue al documento

// Los rangos con algún límite puesto y los recorridos, mientras alguien los tenga. Sin ninguno, de los cambios no llega ni el aviso.
const ranges = new faro.LooseMap(), iterators = new faro.LooseMap();
let isFollowing = false, eachBoundary, removedUnder, leaveField, chosen, reshow, touched;
const follow = (map, one) => { map.set(one, true); if (!isFollowing) faro.followTree((isFollowing = true)); };
const isEmpty = (map) => { for (const _ of map) return false; return true; };
// Varios cambios de un mismo guion se avisan una sola vez.
let isAnnounced = false;
const announce = () => { if (!isAnnounced) { isAnnounced = true; faro.queueTask(() => { isAnnounced = false; faro.fire(document, 'selectionchange'); }); } };
faro.tellSelection = announce;

// Los cambios llegan juntos cuando ya están todos hechos, así que lo de en medio se saca deshaciendo los de detrás.
faro.hook('treeChanged', (list) => {
  const changes = list.map(([parent, removed, added, previous, next]) => ({ parent, removed, added, previous, next }));
  // De cada nodo que se quita, en qué cambios y de dónde.
  const left = new Map();
  changes.forEach(({ parent, removed }, k) => { for (const n of removed) { const all = left.get(n); all ? all.push([k, parent]) : left.set(n, [[k, parent]]); } });
  changes.forEach((change, k) => {
    const { parent, removed, added, previous: prev, next: after } = change;
    const gone = new Map(removed.map((n, i) => [n, i]));
    // El padre que tenía un nodo justo después de este cambio.
    const up = (n) => left.get(n)?.find(([j]) => j > k)?.[1] ?? n.parentNode;
    let at;
    // El sitio del hueco entre los hijos, tal como estaban.
    const place = () => {
      if (at !== undefined) return at;
      if (!prev) return (at = 0);
      const later = changes.slice(k + 1).filter((c) => c.parent === parent);
      if (!later.length) return (at = index(prev) + 1);
      const children = [...parent.childNodes];
      for (const c of later.reverse()) children.splice(c.previous ? children.indexOf(c.previous) + 1 : 0, c.added, ...c.removed);
      return (at = children.indexOf(prev) + 1);
    };
    eachBoundary((node, offset) => {
      if (removed.length) for (let n = node; n; n = up(n)) if (gone.has(n)) return [parent, place()];
      // Lo que entra al final no deja a nadie detrás.
      if (node !== parent || !offset || (!removed.length && !after)) return;
      const i = place();
      let o = offset;
      if (o > i) o -= Math.min(removed.length, o - i);
      if (o > i) o += added;
      if (o !== offset) return [node, o];
    });
    if (removed.length) { removedUnder(change, gone, up); leaveField(gone, up); }
  });
  reshow();
  if (isEmpty(ranges) && isEmpty(iterators)) faro.followTree((isFollowing = false));
});
// Cuando lo que se mueve de lo elegido está en un texto, se avisa; si solo se corren los hijos de un elemento, no. Así lo hace Chromium.
const inText = (move) => eachBoundary(move, (r, from, to) => { if (r === chosen() && (faro.isCharacters(from) || faro.isCharacters(to))) announce(); });
faro.hook('dataReplaced', (data, offset, count, size) => {
  inText((n, o) => { if (n === data && o > offset) return [n, o <= offset + count ? offset : o + size - count]; });
  reshow();
});
faro.hook('textSplit', (text, offset, rest) => {
  const p = rest.parentNode, i = p ? index(rest) : 0;
  inText((n, o) => {
    if (n === text && o > offset) return p ? [rest, o - offset] : [n, offset];
    if (p && n === p && o === i) return [n, o + 1];
  });
  reshow();
});
// Se llama antes de juntarlos. Lo que señalaba a un texto que va a desaparecer pasa al que se queda con lo suyo; quitarlos viene después.
faro.hook('normalizing', (root) => {
  inText((n, o) => {
    const child = n.nodeType === 3 ? n : n.childNodes[o];
    // Como Chromium, que quita sin más los vacíos que no tienen ya nada detrás.
    let full = child;
    while (full?.nodeType === 3 && !full.length) full = full.nextSibling;
    if (full?.nodeType !== 3 || child === root || !root.contains(child)) return;
    let head = null, before = 0;
    for (let p = child.previousSibling; p?.nodeType === 3; p = p.previousSibling) { if (p.length) head = p; before += p.length; }
    if (head) return [head, n === child ? before + o : before];
  });
});

// ---------------------------------------------------------------------- recorridos

class NodeFilter {}
faro.constants(NodeFilter, { FILTER_ACCEPT: 1, FILTER_REJECT: 2, FILTER_SKIP: 3, SHOW_ALL: 0xffffffff, SHOW_ELEMENT: 1, SHOW_ATTRIBUTE: 2, SHOW_TEXT: 4, SHOW_CDATA_SECTION: 8, SHOW_PROCESSING_INSTRUCTION: 64, SHOW_COMMENT: 128, SHOW_DOCUMENT: 256, SHOW_DOCUMENT_TYPE: 512, SHOW_DOCUMENT_FRAGMENT: 1024 });
const test = (show, f, n) => { if (!((1 << (n.nodeType - 1)) & show)) return 3; return f ? Number(typeof f === 'function' ? f(n) : f.acceptNode(n)) : 1; };
const next = (n, root) => n.firstChild ?? skip(n, root), skip = (n, root) => { while (n && n !== root) { if (n.nextSibling) return n.nextSibling; n = n.parentNode; } return null; };
const previous = (n, root) => { if (n === root) return null; if (!n.previousSibling) return n.parentNode; n = n.previousSibling; while (n.lastChild) n = n.lastChild; return n; };
class TreeWalker {
  #root; #show; #filter; #now;
  constructor(root, show = 0xffffffff, filter = null) { if (!faro.nodeKind(root)) throw new TypeError("Failed to execute 'createTreeWalker' on 'Document': parameter 1 is not of type 'Node'."); this.#root = this.#now = root; this.#show = show >>> 0; this.#filter = filter ?? null; }
  get root() { return this.#root; } get whatToShow() { return this.#show; } get filter() { return this.#filter; } get currentNode() { return this.#now; }
  set currentNode(n) { if (!faro.nodeKind(n)) throw new TypeError("Failed to set the 'currentNode' property on 'TreeWalker': Failed to convert value to 'Node'."); this.#now = n; }
  #test(n) { return test(this.#show, this.#filter, n); }
  parentNode() { let n = this.#now; while (n && n !== this.#root) { n = n.parentNode; if (n && this.#test(n) === 1) return (this.#now = n); } return null; }
  #child(first) { const down = first ? 'firstChild' : 'lastChild', side = first ? 'nextSibling' : 'previousSibling'; let n = this.#now[down]; while (n) { const r = this.#test(n); if (r === 1) return (this.#now = n); if (r === 3 && n[down]) { n = n[down]; continue; } while (n) { if (n[side]) { n = n[side]; break; } n = n.parentNode; if (!n || n === this.#root || n === this.#now) return null; } } return null; }
  firstChild() { return this.#child(true); } lastChild() { return this.#child(false); }
  #sibling(fwd) { const side = fwd ? 'nextSibling' : 'previousSibling', down = fwd ? 'firstChild' : 'lastChild'; let n = this.#now; if (n === this.#root) return null; for (;;) { let s = n[side]; while (s) { n = s; const r = this.#test(n); if (r === 1) return (this.#now = n); s = r === 2 || !n[down] ? n[side] : n[down]; } n = n.parentNode; if (!n || n === this.#root || this.#test(n) === 1) return null; } }
  nextSibling() { return this.#sibling(true); } previousSibling() { return this.#sibling(false); }
  nextNode() { let n = this.#now, r = 1; for (;;) { n = r !== 2 ? next(n, this.#root) : skip(n, this.#root); if (!n) return null; r = this.#test(n); if (r === 1) return (this.#now = n); } }
  previousNode() { let n = this.#now; while (n !== this.#root) { let s = n.previousSibling; while (s) { n = s; const r = this.#test(n); if (r !== 2 && n.lastChild) { s = n.lastChild; continue; } if (r === 1) return (this.#now = n); s = n.previousSibling; } if (n === this.#root || !n.parentNode) return null; n = n.parentNode; if (this.#test(n) === 1) return (this.#now = n); } return null; }
}
class NodeIterator {
  #root; #show; #filter; #at; #before = true;
  constructor(root, show = 0xffffffff, filter = null) { this.#root = this.#at = root; this.#show = show >>> 0; this.#filter = filter ?? null; follow(iterators, this); }
  get root() { return this.#root; } get whatToShow() { return this.#show; } get filter() { return this.#filter; }
  #test(n) { return test(this.#show, this.#filter, n); }
  get referenceNode() { return this.#at; } get pointerBeforeReferenceNode() { return this.#before; }
  nextNode() { let n = this.#at; for (;;) { if (this.#before) this.#before = false; else n = next(n, this.#root); if (!n) return null; if (this.#test(n) === 1) return (this.#at = n); } }
  previousNode() { let n = this.#at; for (;;) { if (!this.#before) this.#before = true; else n = previous(n, this.#root); if (!n) return null; if (this.#test(n) === 1) return (this.#at = n); } }
  detach() {}
  static {
    // Antes de que el nodo en el que está se vaya con lo que se quita, se muda (DOM, «NodeIterator pre-remove steps»). De quitar varios hijos de golpe se
    // ocupa uno detrás de otro con todos aún en su sitio, como Chromium.
    removedUnder = ({ parent, removed, previous: prev, next: after }, gone, up) => {
      for (const [it] of iterators) {
        let n = it.#at;
        while (n && !gone.has(n)) n = up(n);
        if (!n) continue;
        let i = gone.get(n);
        n = parent;
        while (n && n !== it.#root) n = up(n);
        if (!n) continue;
        for (; i < removed.length; i++) {
          if (it.#before) {
            const to = removed[i + 1] ?? after ?? skip(parent, it.#root);
            if (to) { it.#at = to; if (to === removed[i + 1]) continue; break; }
            it.#before = false;
          }
          let last = i ? removed[i - 1] : prev;
          while (last?.lastChild) last = last.lastChild;
          it.#at = last ?? parent;
          break;
        }
      }
    };
  }
}
expose(NodeFilter, TreeWalker, NodeIterator);

// ---------------------------------------------------------------------- rangos y selección

const length = (n) => (n.nodeType === 10 ? 0 : faro.isCharacters(n) ? n.length : n.childNodes.length), index = (n) => { let i = 0; while ((n = n.previousSibling)) i++; return i; };
const order = (a, ao, b, bo) => {
  if (a === b) return Math.sign(ao - bo);
  const p = a.compareDocumentPosition(b);
  if (p & 2) return -order(b, bo, a, ao);
  if (p & 16) { let c = b; while (c.parentNode !== a) c = c.parentNode; return index(c) < ao ? 1 : -1; }
  return -1;
};
// Para `expand`: la caja en la que está un nodo, y sus textos seguidos.
const blockOf = (n) => { let e = n.nodeType === 1 ? n : n.parentElement; while (e?.parentElement && getComputedStyle(e).display.startsWith('inline')) e = e.parentElement; return e ?? document.body; };
const textsOf = (box) => {
  const walk = document.createTreeWalker(box, NodeFilter.SHOW_TEXT), out = [];
  for (let n = walk.nextNode(); n; n = walk.nextNode()) if (!['SCRIPT', 'STYLE', 'TEMPLATE', 'NOSCRIPT'].includes(n.parentElement?.tagName)) out.push(n);
  return out;
};
/** Amplía un rango hasta las palabras, las frases o las cajas enteras en las que empieza y acaba. */
const expandRange = (range, unit) => {
  const { startContainer: a, endContainer: b, startOffset: ao, endOffset: bo } = range;
  if (unit === 'block' || unit === 'document') {
    // Los espacios sueltos entre etiquetas no cuentan.
    const filled = (box) => textsOf(box).filter((t) => t.data.trim());
    const first = filled(unit === 'block' ? blockOf(a) : document.body), last = filled(unit === 'block' ? blockOf(b) : document.body);
    if (first.length && last.length) { range.setStart(first[0], 0); range.setEnd(last[last.length - 1], last[last.length - 1].length); }
    return;
  }
  if (unit !== 'word' && unit !== 'sentence') return;
  const texts = textsOf(blockOf(a)), all = texts.map((t) => t.data).join('');
  const place = (node, offset) => { let at = 0; for (const t of texts) { if (t === node) return at + offset; at += t.length; } return -1; };
  const spot = (o) => { for (const t of texts) { if (o <= t.length) return [t, o]; o -= t.length; } return null; };
  const from = place(a, ao), to = place(b, bo);
  if (from < 0 || to < 0) return;
  let start = 0, end = all.length;
  for (const { index, segment } of new Intl.Segmenter(undefined, { granularity: unit }).segment(all)) {
    if (index <= from && from < index + segment.length) start = index;
    if (index <= to && to < index + segment.length) { end = index + segment.length; break; }
  }
  range.setStart(...spot(start)); range.setEnd(...spot(end));
};
let NodeRange, Range, StaticRange;
/** Los límites de un rango son de esta clase, pero los mueven los de `Range`: por eso las que heredan van dentro. */
class AbstractRange {
  #a; #ao; #b; #bo; #isStatic;
  constructor(key, a, ao, b, bo, isStatic = false) { if (key !== ranges) throw new TypeError("Failed to construct 'AbstractRange': Illegal constructor"); this.#a = a; this.#ao = ao; this.#b = b; this.#bo = bo; this.#isStatic = isStatic; }
  // Los nodos pueden haberse acortado desde que se puso el límite.
  get startOffset() { return this.#isStatic ? this.#ao : Math.min(this.#ao, length(this.#a)); } get endOffset() { return this.#isStatic ? this.#bo : Math.min(this.#bo, length(this.#b)); }
  get collapsed() { return this.#a === this.#b && this.startOffset === this.endOffset; }
  static {
    NodeRange = class NodeRange extends AbstractRange { get startContainer() { return this.#a; } get endContainer() { return this.#b; } };
    StaticRange = class StaticRange extends NodeRange { constructor({ startContainer, startOffset, endContainer, endOffset }) { super(ranges, startContainer, startOffset >>> 0, endContainer, endOffset >>> 0, true); } };
    Range = class Range extends NodeRange {
      constructor() { super(ranges, document, 0, document, 0); }
      expand(unit = '') { expandRange(this, String(unit)); }
      get commonAncestorContainer() { let n = this.#a; while (n && !n.contains(this.#b)) n = n.parentNode; return n ?? document; }
      static #check(n, o) { if (n.nodeType === 10) faro.fail('InvalidNodeTypeError', "Failed to execute 'setStart' on 'Range': The node provided is of type 'html'."); if (o > length(n)) faro.fail('IndexSizeError', `Failed to execute 'setStart' on 'Range': The offset ${o} is larger than the node's length (${length(n)}).`); }
      setStart(n, o) { o >>>= 0; Range.#check(n, o); this.#a = n; this.#ao = o; if (n.getRootNode() !== this.#b.getRootNode() || order(n, o, this.#b, this.#bo) > 0) { this.#b = n; this.#bo = o; } follow(ranges, this); touched(this); }
      setEnd(n, o) { o >>>= 0; Range.#check(n, o); this.#b = n; this.#bo = o; if (n.getRootNode() !== this.#a.getRootNode() || order(this.#a, this.#ao, n, o) > 0) { this.#a = n; this.#ao = o; } follow(ranges, this); touched(this); }
      setStartBefore(n) { this.setStart(parent(n), index(n)); } setStartAfter(n) { this.setStart(parent(n), index(n) + 1); } setEndBefore(n) { this.setEnd(parent(n), index(n)); } setEndAfter(n) { this.setEnd(parent(n), index(n) + 1); }
      collapse(toStart = false) { if (toStart) { this.#b = this.#a; this.#bo = this.#ao; } else { this.#a = this.#b; this.#ao = this.#bo; } touched(this); }
      static {
        // `move` dice dónde queda un límite, o nada si no se mueve.
        eachBoundary = (move, moved) => {
          for (const [r] of ranges) {
            const a = move(r.#a, r.#ao), b = move(r.#b, r.#bo);
            if (a) { moved?.(r, r.#a, a[0]); [r.#a, r.#ao] = a; }
            if (b) { moved?.(r, r.#b, b[0]); [r.#b, r.#bo] = b; }
          }
        };
      }
      selectNode(n) { const p = parent(n), i = index(n); this.setStart(p, i); this.setEnd(p, i + 1); } selectNodeContents(n) { this.setStart(n, 0); this.setEnd(n, length(n)); }
      cloneRange() { const r = new Range(); r.setStart(this.#a, this.startOffset); r.setEnd(this.#b, this.endOffset); return r; } detach() {}
      compareBoundaryPoints(how, o) { const p = (r, end) => (end ? [r.endContainer, r.endOffset] : [r.startContainer, r.startOffset]); return order(...p(this, how === 1 || how === 2), ...p(o, how === 2 || how === 3)); }
      comparePoint(n, o) { return order(n, o, this.#a, this.startOffset) < 0 ? -1 : order(n, o, this.#b, this.endOffset) > 0 ? 1 : 0; } isPointInRange(n, o) { return n.getRootNode() === this.#a.getRootNode() && this.comparePoint(n, o) === 0; }
      intersectsNode(n) { const p = n.parentNode; return !p || (order(p, index(n), this.#b, this.endOffset) < 0 && order(p, index(n) + 1, this.#a, this.startOffset) > 0); }
      toString() { return faro.textsIn(this).map(([n, from, to]) => n.data.slice(from, to)).join(''); }
      getClientRects() {
        // De un elemento que está entero dentro cuentan sus cajas y las letras que lleva, pero no las cajas de lo que contiene.
        const out = [], top = this.commonAncestorContainer, whole = (n) => { const p = n.parentNode; return p && order(p, index(n), this.#a, this.startOffset) >= 0 && order(p, index(n) + 1, this.#b, this.endOffset) <= 0; };
        for (let n = top; n; n = next(n, top)) {
          if (!this.intersectsNode(n)) continue;
          if (n.nodeType === 3) { const from = n === this.#a ? this.startOffset : 0, to = n === this.#b ? this.endOffset : n.length; if (to > from) out.push(...faro.textRects(n, from, to)); }
          else if (n.nodeType === 1 && whole(n) && !(n.parentNode.nodeType === 1 && whole(n.parentNode))) out.push(...faro.rects(n));
        }
        return faro.rectList(out);
      }
      getBoundingClientRect() { const all = [...this.getClientRects()]; if (!all.length) return new DOMRect(); const x = Math.min(...all.map((r) => r.left)), y = Math.min(...all.map((r) => r.top)); return new DOMRect(x, y, Math.max(...all.map((r) => r.right)) - x, Math.max(...all.map((r) => r.bottom)) - y); }
      #take(cut) {
        // Copia o saca lo que abarca. Con `cut`, el rango se queda en el hueco.
        const out = document.createDocumentFragment(), a = this.#a, ao = this.startOffset, b = this.#b, bo = this.endOffset;
        if (this.collapsed) return out;
        if (a === b && faro.isCharacters(a)) { const c = a.cloneNode(); c.data = a.data.slice(ao, bo); out.append(c); if (cut) { a.replaceData(ao, bo - ao, ''); this.collapse(true); } return out; }
        const top = this.commonAncestorContainer, whole = (n) => order(n.parentNode, index(n), a, ao) >= 0 && order(n.parentNode, index(n) + 1, b, bo) <= 0;
        const place = cut && (a.contains(b) ? [a, ao] : (() => { let n = a; while (n.parentNode && !n.parentNode.contains(b)) n = n.parentNode; return [n.parentNode, index(n) + 1]; })());
        // Primero se mira todo y después se saca: al sacar, este rango se va moviendo.
        const plan = (from) => [...from.childNodes].filter((n) => this.intersectsNode(n)).map((n) => { const all = whole(n); return [n, all, all || faro.isCharacters(n) ? null : plan(n)]; });
        const later = [];
        const apply = (steps, to) => {
          for (const [n, all, inner] of steps) {
            if (all) { to.append(cut ? n : n.cloneNode(true)); continue; }
            const c = n.cloneNode();
            if (inner) apply(inner, c); else { const s = n === a ? ao : 0, e = n === b ? bo : n.length; c.data = n.data.slice(s, e); if (cut) later.push(() => n.replaceData(s, e - s, '')); }
            to.append(c);
          }
        };
        apply(plan(top), out);
        later.forEach((f) => f());
        if (cut) { this.setStart(place[0], Math.min(place[1], length(place[0]))); this.collapse(true); }
        return out;
      }
      cloneContents() { return this.#take(false); } extractContents() { return this.#take(true); } deleteContents() { this.#take(true); }
      insertNode(n) { let at = this.#a, before; if (at.nodeType === 3) { before = this.startOffset ? at.splitText(this.startOffset) : at; at = before.parentNode; } else before = at.childNodes[this.startOffset] ?? null; if (before === n) before = n.nextSibling; const wasCollapsed = this.collapsed, last = n.nodeType === 11 ? n.lastChild : n; at.insertBefore(n, before); if (wasCollapsed && last) this.setEnd(at, index(last) + 1); }
      surroundContents(n) { const c = this.extractContents(); n.replaceChildren(); this.insertNode(n); n.append(c); this.selectNode(n); }
      createContextualFragment(html) { const t = document.createElement('template'); t.innerHTML = html; const f = document.createDocumentFragment(); f.append(...document.importNode(t.content, true).childNodes); faro.renewScripts(f); return f; }
    };
  }
}
/** Los trozos de texto que abarca un rango: [nodo, desde, hasta]. */
faro.textsIn = (range) => {
  const out = [], { commonAncestorContainer: top, startContainer: a, startOffset: ao, endContainer: b, endOffset: bo } = range;
  for (let n = top; n; n = next(n, top)) if (n.nodeType === 3 && range.intersectsNode(n)) { const from = n === a ? ao : 0, to = n === b ? bo : n.length; if (to > from) out.push([n, from, to]); }
  if (top.nodeType === 3 && !out.length && bo > ao) out.push([top, ao, bo]);
  return out;
};
const parent = (n) => n.parentNode ?? faro.fail('InvalidNodeTypeError', "Failed to execute on 'Range': the given Node has no parent.");
faro.constants(Range, { START_TO_START: 0, START_TO_END: 1, END_TO_END: 2, END_TO_START: 3 });
// Lo elegido es una sola cosa, se mire desde donde se mire. El sentido: hacia delante, hacia atrás o ninguno, que es lo que queda al darle un rango hecho o al
// cambiarlo a mano. `placed` es lo que se enseña, y con `isCited` lo ha dado la página por el documento, que se lo devuelve tal cual. Si está dentro de un campo,
// `inField`, por fuera es el sitio del campo, esté donde esté, y lo que pone lo dice él. Si la página ya tiene ese rango, `isHeld`, se queda donde esté el rango.
let picked = null, way = 0, placed = [], isCited = false, inField = null, isHeld = false;
/** Vuelve a enseñar lo elegido si se ha movido. */
reshow = () => {
  const now = picked ? [picked.startContainer, picked.startOffset, picked.endContainer, picked.endOffset] : [];
  if (now.length === placed.length && now.every((v, i) => v === placed[i])) return false;
  placed = now; faro.showSelection(...now); return true;
};
chosen = () => picked;
/** Si se ha quitado el campo en el que está lo elegido, queda un punto donde estaba. */
leaveField = (gone, up) => { for (let n = inField; n; n = up(n)) if (gone.has(n)) { inField = null; return; } };
touched = (r) => { if (r === picked && reshow()) { way = 0; inField = null; announce(); } };
/** Un límite visto desde una raíz: lo de una sombra de más adentro queda donde su anfitrión. Nada si desde ahí no se llega. */
const seenFrom = (root, n, o) => {
  for (let at = n; ;) {
    const own = at.getRootNode();
    if (own === root) return at === n ? [n, o] : [at.parentNode, index(at)];
    if (!faro.isShadow(own)) return null;
    at = own.host;
  }
};
class Selection {
  // Desde dónde se mira: el documento, la raíz de una sombra o, si no se dice, Faro, que lo ve todo.
  #from;
  constructor(key, from) { if (key !== ranges) throw new TypeError("Failed to construct 'Selection': Illegal constructor"); this.#from = from; }
  #set(r, to = 1) { picked = r; way = to; inField = null; isCited = this.#from === document; placed = []; if (!reshow()) faro.showSelection(); announce(); }
  get #r() {
    const from = this.#from;
    if (inField?.parentNode && !isHeld && (picked.startContainer !== inField.parentNode || picked.startOffset !== index(inField))) picked = pointAt(inField);
    if (!picked || !from || (from === document && isCited)) return picked;
    const a = seenFrom(from, picked.startContainer, picked.startOffset), b = seenFrom(from, picked.endContainer, picked.endOffset);
    if (!a || !b) return null;
    if (a[0] === picked.startContainer && b[0] === picked.endContainer) return picked;
    const r = new Range(); r.setStart(...a); r.setEnd(...b); return r;
  }
  #need(what, why) { return this.#r ?? faro.fail('InvalidStateError', `Failed to execute '${what}' on 'Selection': ${why}`); }
  get rangeCount() { return this.#r ? 1 : 0; } get isCollapsed() { return this.#r?.collapsed ?? true; } get type() { return !this.#r ? 'None' : (inField ? !choiceOf(inField) : picked.collapsed) ? 'Caret' : 'Range'; } get direction() { return this.isCollapsed || !way ? 'none' : way < 0 ? 'backward' : 'forward'; }
  get anchorNode() { const r = this.#r; return (way < 0 ? r?.endContainer : r?.startContainer) ?? null; } get anchorOffset() { const r = this.#r; return (way < 0 ? r?.endOffset : r?.startOffset) ?? 0; } get focusNode() { const r = this.#r; return (way < 0 ? r?.startContainer : r?.endContainer) ?? null; } get focusOffset() { const r = this.#r; return (way < 0 ? r?.startOffset : r?.endOffset) ?? 0; }
  // Los nombres de antes de WebKit.
  get baseNode() { return this.anchorNode; } get baseOffset() { return this.anchorOffset; } get extentNode() { return this.focusNode; } get extentOffset() { return this.focusOffset; }
  /** Lo elegido sin entrar en las sombras que no se den: el límite que esté en una sale a los lados de su anfitrión. */
  getComposedRanges(first) {
    if (!picked) return [];
    const r = picked, roots = [...(first?.shadowRoots ?? [])];
    const isGiven = (root) => roots.some((given) => { for (let s = given; s; s = s.host.getRootNode()) { if (s === root) return true; if (!faro.isShadow(s.host.getRootNode())) return false; } return false; });
    const out = (n, o, after) => { for (let root = n.getRootNode(); faro.isShadow(root) && !isGiven(root); root = n.getRootNode()) { const { host } = root; n = host.parentNode; o = index(host) + after; } return [n, o]; };
    const [startContainer, startOffset] = out(r.startContainer, r.startOffset, 0), [endContainer, endOffset] = out(r.endContainer, r.endOffset, 1);
    return [new StaticRange({ startContainer, startOffset, endContainer, endOffset })];
  }
  getRangeAt(i) { const r = i ? null : this.#r; isHeld ||= r === picked; return r ?? faro.fail('IndexSizeError', `Failed to execute 'getRangeAt' on 'Selection': ${i} is not a valid index.`); }
  addRange(r) { if (!picked) { follow(ranges, r); this.#set(r, 0); } } removeRange(r) { if (r === picked) this.#set(null); } removeAllRanges() { if (picked) this.#set(null); } empty() { this.removeAllRanges(); }
  collapse(n, o = 0) { if (!n) return this.removeAllRanges(); const r = new Range(); r.setStart(n, o); r.collapse(true); this.#set(r); } setPosition(n, o) { this.collapse(n, o); } collapseToStart() { const r = this.#need('collapseToStart', 'there is no selection.'); this.collapse(r.startContainer, r.startOffset); } collapseToEnd() { const r = this.#need('collapseToEnd', 'there is no selection.'); this.collapse(r.endContainer, r.endOffset); }
  extend(n, o = 0) { this.#need('extend', "This Selection object doesn't have any Ranges."); if (inField) return this.collapse(n, o); this.setBaseAndExtent(...(way < 0 ? [picked.endContainer, picked.endOffset] : [picked.startContainer, picked.startOffset]), n, o); } setBaseAndExtent(a, ao, b, bo) { const r = new Range(), back = order(a, ao, b, bo) > 0; if (back) { r.setStart(b, bo); r.setEnd(a, ao); } else { r.setStart(a, ao); r.setEnd(b, bo); } this.#set(r, back ? -1 : 1); }
  selectAllChildren(n) { const r = new Range(); r.selectNodeContents(n); this.#set(r); } containsNode(n, some = false) { return !!picked && !inField && (some ? picked.intersectsNode(n) : order(n.parentNode, index(n), picked.startContainer, picked.startOffset) >= 0 && order(n.parentNode, index(n) + 1, picked.endContainer, picked.endOffset) <= 0); }
  deleteFromDocument() { picked?.deleteContents(); } toString() { return faro.pickedText(false); } modify() {}
}
/** De dónde a dónde va lo elegido en un campo, si hay algo y sigue en la página. */
const choiceOf = (e) => { const all = e.isConnected && faro.isTextField(e) && faro.selection(e); return all && all[0] !== all[1] ? all : null; };
const pointAt = (e) => { const r = new Range(); r.setStart(e.parentNode, index(e)); r.collapse(true); return r; };
/** Lo elegido pasa a estar dentro de un campo. Devuelve si estaba en otra parte. */
faro.enterField = (e) => {
  if (inField === e || !e.parentNode) return false;
  picked = pointAt(e); way = 0; isCited = isHeld = false; inField = e; placed = [];
  reshow(); return true;
};
/** Lo elegido está dentro de un campo. */
faro.isInField = () => !!inField;
/** El texto elegido: el del documento, o el que se lleva al copiar. */
faro.pickedText = (isCopied) => (inField ? (isCopied && inField.type === 'password' ? '' : faro.readField(inField).slice(...choiceOf(inField) ?? [0, 0])) : picked && !picked.collapsed ? faro.readText(picked.startContainer, picked.startOffset, picked.endContainer, picked.endOffset, isCopied) : '');
faro.wholeSelection = new Selection(ranges);
const selection = new Selection(ranges, document), inShadow = new WeakMap();
faro.mixin(ShadowRoot.prototype, { get pointerLockElement() { return null; }, getSelection() { let own = inShadow.get(this); if (!own) inShadow.set(this, (own = new Selection(ranges, this))); return own; } });

G.getSelection = function getSelection() { return selection; };
expose(AbstractRange, NodeRange, StaticRange, Range, Selection);

// ---------------------------------------------------------------------- elementos de la página

const definitions = new Map(), byClass = new Map(), waiting = new Map(), upgraded = new WeakMap(), building = [];
const RESERVED = ['annotation-xml', 'color-profile', 'font-face', 'font-face-src', 'font-face-uri', 'font-face-format', 'font-face-name', 'missing-glyph'];
const definitionOf = (e) => { const name = e.getAttribute('is'); const d = definitions.get(e.localName) ?? (name && definitions.get(name)); return d && d.tag === e.localName ? d : null; };
const guard = (f) => { try { f(); } catch (e) { faro.report(e); } };
const upgrade = (e) => {
  // Lo de dentro de una plantilla, y lo de un documento sin ventana, no se pone en marcha.
  if (upgraded.has(e) || e.ownerDocument !== document) return;
  const d = definitionOf(e);
  if (!d) return;
  upgraded.set(e, d);
  building.push([d, e]);
  try { new d.C(); } catch (error) { faro.report(error); upgraded.set(e, null); return; } finally { building.pop(); }
  faro.setState(e, 'defined', true);
  if (d.changed) for (const { name, value } of [...e.attributes]) if (d.observed.includes(name)) guard(() => d.changed.call(e, name, null, value, null));
};
class CustomElementRegistry {
  define(name, C, o = {}) {
    name = String(name);
    if (typeof C !== 'function') throw new TypeError("Failed to execute 'define' on 'CustomElementRegistry': parameter 2 is not of type 'Function'.");
    if (!(name[0] >= 'a' && name[0] <= 'z') || !name.includes('-') || name !== name.toLowerCase() || RESERVED.includes(name)) faro.fail('SyntaxError', `Failed to execute 'define' on 'CustomElementRegistry': "${name}" is not a valid custom element name`);
    if (definitions.has(name)) faro.fail('NotSupportedError', `Failed to execute 'define' on 'CustomElementRegistry': the name "${name}" has already been used with this registry`);
    if (byClass.has(C)) faro.fail('NotSupportedError', "Failed to execute 'define' on 'CustomElementRegistry': this constructor has already been used with this registry");
    const p = C.prototype, own = (n) => (typeof p[n] === 'function' ? p[n] : null), changed = own('attributeChangedCallback');
    const d = { C, name, tag: o?.extends ?? name, connected: own('connectedCallback'), disconnected: own('disconnectedCallback'), moved: own('connectedMoveCallback'), adopted: own('adoptedCallback'), changed, observed: changed ? [...(C.observedAttributes ?? [])].map(String) : [] };
    definitions.set(name, d); byClass.set(C, d);
    faro.hasCustoms();
    for (const e of faro.customs(document, d.tag, d.tag === name ? null : name)) added(e);
    waiting.get(name)?.resolve(C); waiting.delete(name);
  }
  get(name) { return definitions.get(name)?.C; } getName(C) { return byClass.get(C)?.name ?? null; }
  whenDefined(name) { if (definitions.has(name)) return Promise.resolve(definitions.get(name).C); if (!waiting.has(name)) waiting.set(name, Promise.withResolvers()); return waiting.get(name).promise; }
  upgrade(root) { if (!faro.nodeKind(root)) throw new TypeError("Failed to execute 'upgrade' on 'CustomElementRegistry': parameter 1 is not of type 'Node'."); for (const e of faro.customs(root)) upgrade(e); }
}
// Los que ya saben que están en el documento. Un mismo elemento puede llegar varias veces: con él y con cada antepasado que entra a la vez.
const inside = new WeakSet();
const added = (e) => {
  upgrade(e);
  const d = upgraded.get(e);
  if (!d || inside.has(e) || !e.isConnected) return;
  inside.add(e);
  if (d.connected) guard(() => d.connected.call(e));
};
expose(CustomElementRegistry);
Object.defineProperty(G, 'customElements', { value: new CustomElementRegistry(), enumerable: true, configurable: true });
faro.hook('constructing', (C) => {
  const last = building.at(-1);
  // Mientras se da la clase a un elemento que ya existía, el constructor devuelve ese. Solo una vez.
  if (last && last[0].C === C && last[1]) { const e = last[1]; last[1] = null; return e; }
  const d = byClass.get(C);
  if (!d) return undefined;
  if (d.tag !== d.name) { const e = document.createElement(d.tag); e.setAttribute('is', d.name); upgraded.set(e, d); return e; }
  return d.name;
});
faro.hook('createCustom', (name) => {
  const d = definitions.get(name);
  if (!d || d.tag !== name) return undefined;
  const e = new d.C(); upgraded.set(e, d); faro.setState(e, 'defined', true); return e;
});
const createElement = Document.prototype.createElement;
Document.prototype.createElement = function (name, o) { const e = createElement.call(this, name), is = o?.is; if (is) { e.setAttribute('is', is); upgrade(e); } return e; };
faro.hook('customAdded', (e) => { if (!upgraded.has(e) && byClass.has(e.constructor)) { upgraded.set(e, byClass.get(e.constructor)); faro.setState(e, 'defined', true); } added(e); });
faro.hook('customMoved', (e) => {
  const d = upgraded.get(e);
  if (!d || !inside.has(e)) return;
  if (d.moved) guard(() => d.moved.call(e)); else { guard(() => d.disconnected?.call(e)); guard(() => d.connected?.call(e)); }
});
faro.hook('customRemoved', (e) => { if (inside.delete(e)) upgraded.get(e)?.disconnected?.call(e); });
faro.hook('customAttribute', (e, name, old, value) => { const d = upgraded.get(e) ?? byClass.get(e.constructor); if (d?.changed && d.observed.includes(name)) d.changed.call(e, name, old, value, null); });
faro.hook('customMade', upgrade);

faro.hook('importMap', (source, base) => {
  let map;
  try { map = JSON.parse(source); } catch (e) { faro.report(new TypeError('Failed to parse import map: invalid JSON')); return []; }
  return Object.entries(map?.imports ?? {}).filter(([, v]) => typeof v === 'string').map(([k, v]) => [(k.startsWith('/') || k.startsWith('./') || k.startsWith('../')) ? faro.url(k, base)?.[0] ?? k : k, faro.url(v, base)?.[0] ?? v]);
});
