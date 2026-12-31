// `document`: lo que no es el árbol. También los rangos, los recorridos y los elementos que define la página.
const G = globalThis, { expose } = faro, document = faro.documentNode();
Object.defineProperty(G, 'document', { value: document, enumerable: true, configurable: faro.isWorker() });

// ---------------------------------------------------------------------- Document

const first = (d, tag) => d.getElementsByTagName(tag)[0] ?? null;
faro.mixin(Document.prototype, {
  get body() { return faro.body(this); }, set body(e) { const old = faro.body(this); old ? old.replaceWith(e) : this.documentElement?.append(e); },
  get title() { return (first(this, 'title')?.textContent ?? '').split('\n').join(' ').split('\t').join(' ').split(' ').filter(Boolean).join(' '); },
  set title(v) { let e = first(this, 'title'); if (!e) { e = this.createElement('title'); this.head?.append(e); } e.textContent = v; },
  get URL() { return this === document ? faro.pageUrl() : 'about:blank'; }, get documentURI() { return this.URL; }, get domain() { return this === document ? location.hostname : ''; }, get referrer() { return ''; },
  get location() { return this === document ? G.location : null; }, set location(v) { G.location.href = v; }, get defaultView() { return this === document && !faro.isClosed() ? faro.view() : null; },
  get readyState() { return this === document ? faro.readyState() : 'complete'; }, get currentScript() { return faro.currentScript(); },
  get characterSet() { return 'UTF-8'; }, get charset() { return 'UTF-8'; }, get inputEncoding() { return 'UTF-8'; }, get lastModified() { const d = new Date(), p = (n) => String(n).padStart(2, '0'); return `${p(d.getMonth() + 1)}/${p(d.getDate())}/${d.getFullYear()} ${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`; },
  get hidden() { return faro.isHidden(); }, get visibilityState() { return faro.isHidden() ? 'hidden' : 'visible'; }, hasFocus() { return faro.hasFocus(); }, get designMode() { return 'off'; }, set designMode(v) {}, get dir() { return this.documentElement?.dir ?? ''; }, set dir(v) { this.documentElement.dir = v; },
  get images() { return faro.collection(this, 'images'); }, get forms() { return faro.collection(this, 'forms'); }, get links() { return faro.collection(this, 'links'); }, get scripts() { return faro.collection(this, 'scripts'); }, get embeds() { return faro.collection(this, 'none'); }, get plugins() { return this.embeds; },
  getElementsByName(n) { return this.querySelectorAll(`[name="${CSS.escape(n)}"]`); },
  get activeElement() { return faro.activeIn(this) ?? this.body; }, get scrollingElement() { return this.compatMode === 'CSS1Compat' ? this.documentElement : this.body; }, get fullscreenElement() { return null; }, get fullscreenEnabled() { return false; }, exitFullscreen() { return Promise.resolve(); }, get pointerLockElement() { return null; },
  get styleSheets() { return faro.sheetList(this); }, get adoptedStyleSheets() { return faro.adoptedSheets(this); }, set adoptedStyleSheets(v) { faro.adoptedSheets(this, v); },
  get cookie() { if (this !== document) return ''; if (faro.forbids('origin')) faro.fail('SecurityError', "Failed to read the 'cookie' property from 'Document': The document is sandboxed and lacks the 'allow-same-origin' flag."); return faro.cookies(); },
  set cookie(v) { if (this !== document) return; if (faro.forbids('origin')) faro.fail('SecurityError', "Failed to set the 'cookie' property on 'Document': The document is sandboxed and lacks the 'allow-same-origin' flag."); faro.setCookie(String(v)); },
  get implementation() { return implementation; }, get fonts() { return faro.fonts; },
  elementFromPoint(x, y) { return this.elementsFromPoint(x, y)[0] ?? null; }, elementsFromPoint(x, y) { return faro.hit(+x, +y).map((e) => { while (faro.isShadow(e.getRootNode())) e = e.getRootNode().host; return e; }).filter((e, i, all) => all.indexOf(e) === i); },
  createEvent(name) { const kinds = { event: 'Event', events: 'Event', htmlevents: 'Event', customevent: 'CustomEvent', mouseevent: 'MouseEvent', mouseevents: 'MouseEvent', uievent: 'UIEvent', uievents: 'UIEvent', keyboardevent: 'KeyboardEvent', messageevent: 'MessageEvent', focusevent: 'FocusEvent' }; const c = G[kinds[String(name).toLowerCase()]]; return c ? new c('') : faro.fail('NotSupportedError', `Failed to execute 'createEvent' on 'Document': The provided event type ('${name}') is invalid.`); },
  createRange() { return new Range(); }, createTreeWalker(root, show, filter) { return new TreeWalker(root, show, filter); }, createNodeIterator(root, show, filter) { return new NodeIterator(root, show, filter); },
  getSelection() { return selection; }, execCommand() { return false; }, queryCommandSupported() { return false; }, startViewTransition(f) { const done = Promise.resolve(f?.()); return { ready: done, finished: done, updateCallbackDone: done, skipTransition() {} }; },
  write(...parts) { faro.write(parts.join('')); }, writeln(...parts) { faro.write(parts.join('') + '\n'); }, open(url, name) { if (arguments.length > 2) return G.open(url, name); if (this !== document) faro.fail('InvalidStateError', "Failed to execute 'open' on 'Document': Only documents with a browsing context can be opened."); faro.openDocument(); return this; }, close() { if (this === document) faro.closeDocument(); },
  get anchors() { return this.querySelectorAll('a[name]'); }, get applets() { return faro.collection(this, 'none'); }, get rootElement() { const e = this.documentElement; return e?.localName === 'svg' ? e : null; },
  get wasDiscarded() { return false; }, get prerendering() { return false; }, get webkitHidden() { return this.hidden; }, get webkitVisibilityState() { return this.visibilityState; }, get webkitFullscreenElement() { return null; }, get webkitFullscreenEnabled() { return false; },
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
faro.mixin(Node.prototype, {
  lookupNamespaceURI(prefix) { for (let e = this.nodeType === 1 ? this : this.nodeType === 9 ? this.documentElement : this.parentElement; e; e = e.parentElement) { if ((e.prefix ?? null) === (prefix || null)) return e.namespaceURI; const own = e.getAttribute(prefix ? 'xmlns:' + prefix : 'xmlns'); if (own !== null) return own || null; } return null; },
  isDefaultNamespace(ns) { return (this.lookupNamespaceURI(null) ?? null) === (ns || null); }, lookupPrefix(ns) { for (let e = this.nodeType === 1 ? this : this.parentElement; e; e = e.parentElement) if (e.namespaceURI === ns && e.prefix) return e.prefix; return null; },
});

// ---------------------------------------------------------------------- recorridos

class NodeFilter {}
faro.constants(NodeFilter, { FILTER_ACCEPT: 1, FILTER_REJECT: 2, FILTER_SKIP: 3, SHOW_ALL: 0xffffffff, SHOW_ELEMENT: 1, SHOW_ATTRIBUTE: 2, SHOW_TEXT: 4, SHOW_CDATA_SECTION: 8, SHOW_PROCESSING_INSTRUCTION: 64, SHOW_COMMENT: 128, SHOW_DOCUMENT: 256, SHOW_DOCUMENT_TYPE: 512, SHOW_DOCUMENT_FRAGMENT: 1024 });
const test = (w, n) => { if (!((1 << (n.nodeType - 1)) & w.whatToShow)) return 3; const f = w.filter; return f ? Number(typeof f === 'function' ? f(n) : f.acceptNode(n)) : 1; };
const next = (n, root) => n.firstChild ?? skip(n, root), skip = (n, root) => { while (n && n !== root) { if (n.nextSibling) return n.nextSibling; n = n.parentNode; } return null; };
const previous = (n, root) => { if (n === root) return null; if (!n.previousSibling) return n.parentNode; n = n.previousSibling; while (n.lastChild) n = n.lastChild; return n; };
class TreeWalker {
  constructor(root, show = 0xffffffff, filter = null) { if (!faro.nodeKind(root)) throw new TypeError("Failed to execute 'createTreeWalker' on 'Document': parameter 1 is not of type 'Node'."); Object.defineProperties(this, { root: { value: root }, whatToShow: { value: show >>> 0 }, filter: { value: filter } }); this.currentNode = root; }
  parentNode() { let n = this.currentNode; while (n && n !== this.root) { n = n.parentNode; if (n && test(this, n) === 1) return (this.currentNode = n); } return null; }
  #child(first) { const down = first ? 'firstChild' : 'lastChild', side = first ? 'nextSibling' : 'previousSibling'; let n = this.currentNode[down]; while (n) { const r = test(this, n); if (r === 1) return (this.currentNode = n); if (r === 3 && n[down]) { n = n[down]; continue; } while (n) { if (n[side]) { n = n[side]; break; } n = n.parentNode; if (!n || n === this.root || n === this.currentNode) return null; } } return null; }
  firstChild() { return this.#child(true); } lastChild() { return this.#child(false); }
  #sibling(fwd) { const side = fwd ? 'nextSibling' : 'previousSibling', down = fwd ? 'firstChild' : 'lastChild'; let n = this.currentNode; if (n === this.root) return null; for (;;) { let s = n[side]; while (s) { n = s; const r = test(this, n); if (r === 1) return (this.currentNode = n); s = r === 2 || !n[down] ? n[side] : n[down]; } n = n.parentNode; if (!n || n === this.root || test(this, n) === 1) return null; } }
  nextSibling() { return this.#sibling(true); } previousSibling() { return this.#sibling(false); }
  nextNode() { let n = this.currentNode, r = 1; for (;;) { n = r !== 2 ? next(n, this.root) : skip(n, this.root); if (!n) return null; r = test(this, n); if (r === 1) return (this.currentNode = n); } }
  previousNode() { let n = this.currentNode; while (n !== this.root) { let s = n.previousSibling; while (s) { n = s; const r = test(this, n); if (r !== 2 && n.lastChild) { s = n.lastChild; continue; } if (r === 1) return (this.currentNode = n); s = n.previousSibling; } if (n === this.root || !n.parentNode) return null; n = n.parentNode; if (test(this, n) === 1) return (this.currentNode = n); } return null; }
}
class NodeIterator {
  #before = true;
  constructor(root, show = 0xffffffff, filter = null) { Object.defineProperties(this, { root: { value: root }, whatToShow: { value: show >>> 0 }, filter: { value: filter } }); this.referenceNode = root; }
  get pointerBeforeReferenceNode() { return this.#before; }
  nextNode() { let n = this.referenceNode; for (;;) { if (this.#before) this.#before = false; else n = next(n, this.root); if (!n) return null; if (test(this, n) === 1) return (this.referenceNode = n); } }
  previousNode() { let n = this.referenceNode; for (;;) { if (!this.#before) this.#before = true; else n = previous(n, this.root); if (!n) return null; if (test(this, n) === 1) return (this.referenceNode = n); } }
  detach() {}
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
class AbstractRange {}
class StaticRange extends AbstractRange { constructor(o) { super(); Object.assign(this, o); } get collapsed() { return this.startContainer === this.endContainer && this.startOffset === this.endOffset; } }
class Range extends AbstractRange {
  #a = document; #ao = 0; #b = document; #bo = 0;
  // Los nodos pueden haberse acortado desde que se puso el límite.
  get startContainer() { return this.#a; } get startOffset() { return Math.min(this.#ao, length(this.#a)); } get endContainer() { return this.#b; } get endOffset() { return Math.min(this.#bo, length(this.#b)); }
  get collapsed() { return this.#a === this.#b && this.startOffset === this.endOffset; }
  get commonAncestorContainer() { let n = this.#a; while (n && !n.contains(this.#b)) n = n.parentNode; return n ?? document; }
  static #check(n, o) { if (n.nodeType === 10) faro.fail('InvalidNodeTypeError', "Failed to execute 'setStart' on 'Range': The node provided is of type 'html'."); if (o > length(n)) faro.fail('IndexSizeError', `Failed to execute 'setStart' on 'Range': The offset ${o} is larger than the node's length (${length(n)}).`); }
  setStart(n, o) { o >>>= 0; Range.#check(n, o); this.#a = n; this.#ao = o; if (n.getRootNode() !== this.#b.getRootNode() || order(n, o, this.#b, this.#bo) > 0) { this.#b = n; this.#bo = o; } }
  setEnd(n, o) { o >>>= 0; Range.#check(n, o); this.#b = n; this.#bo = o; if (n.getRootNode() !== this.#a.getRootNode() || order(this.#a, this.#ao, n, o) > 0) { this.#a = n; this.#ao = o; } }
  setStartBefore(n) { this.setStart(parent(n), index(n)); } setStartAfter(n) { this.setStart(parent(n), index(n) + 1); } setEndBefore(n) { this.setEnd(parent(n), index(n)); } setEndAfter(n) { this.setEnd(parent(n), index(n) + 1); }
  collapse(toStart = false) { if (toStart) { this.#b = this.#a; this.#bo = this.#ao; } else { this.#a = this.#b; this.#ao = this.#bo; } }
  selectNode(n) { const p = parent(n), i = index(n); this.setStart(p, i); this.setEnd(p, i + 1); } selectNodeContents(n) { this.setStart(n, 0); this.setEnd(n, length(n)); }
  cloneRange() { const r = new Range(); r.setStart(this.#a, this.startOffset); r.setEnd(this.#b, this.endOffset); return r; } detach() {}
  compareBoundaryPoints(how, o) { const p = (r, end) => (end ? [r.endContainer, r.endOffset] : [r.startContainer, r.startOffset]); return order(...p(this, how === 1 || how === 2), ...p(o, how === 2 || how === 3)); }
  comparePoint(n, o) { return order(n, o, this.#a, this.startOffset) < 0 ? -1 : order(n, o, this.#b, this.endOffset) > 0 ? 1 : 0; } isPointInRange(n, o) { return n.getRootNode() === this.#a.getRootNode() && this.comparePoint(n, o) === 0; }
  intersectsNode(n) { const p = n.parentNode; return !p || (order(p, index(n), this.#b, this.endOffset) < 0 && order(p, index(n) + 1, this.#a, this.startOffset) > 0); }
  /** Los trozos de texto que abarca. */
  _texts() { const out = []; const top = this.commonAncestorContainer; for (let n = top; n; n = next(n, top)) if (n.nodeType === 3 && this.intersectsNode(n)) { const from = n === this.#a ? this.startOffset : 0, to = n === this.#b ? this.endOffset : n.length; if (to > from) out.push([n, from, to]); } if (top.nodeType === 3 && !out.length && this.endOffset > this.startOffset) out.push([top, this.startOffset, this.endOffset]); return out; }
  toString() { return this._texts().map(([n, from, to]) => n.data.slice(from, to)).join(''); }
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
    const visit = (from, to) => {
      for (const n of [...from.childNodes]) {
        if (!this.intersectsNode(n)) continue;
        if (whole(n)) { to.append(cut ? n : n.cloneNode(true)); continue; }
        const c = n.cloneNode();
        if (faro.isCharacters(n)) { const s = n === a ? ao : 0, e = n === b ? bo : n.length; c.data = n.data.slice(s, e); if (cut) later.push(() => n.replaceData(s, e - s, '')); } else visit(n, c);
        to.append(c);
      }
    };
    const later = [];
    if (cut) { const copy = this.cloneRange(); copy.#frozen(visit, top, out, later); } else visit(top, out);
    later.forEach((f) => f());
    if (cut) { this.setStart(...[place[0], Math.min(place[1], length(place[0]))]); this.collapse(true); }
    return out;
  }
  #frozen(visit, top, out) { visit(top, out); }
  cloneContents() { return this.#take(false); } extractContents() { return this.#take(true); } deleteContents() { this.#take(true); }
  insertNode(n) { let at = this.#a, before; if (at.nodeType === 3) { before = this.startOffset ? at.splitText(this.startOffset) : at; at = before.parentNode; } else before = at.childNodes[this.startOffset] ?? null; if (before === n) before = n.nextSibling; const wasCollapsed = this.collapsed, last = n.nodeType === 11 ? n.lastChild : n; at.insertBefore(n, before); if (wasCollapsed && last) this.setEnd(at, index(last) + 1); }
  surroundContents(n) { const c = this.extractContents(); n.replaceChildren(); this.insertNode(n); n.append(c); this.selectNode(n); }
  createContextualFragment(html) { const t = document.createElement('template'); t.innerHTML = html; const f = document.createDocumentFragment(); f.append(...document.importNode(t.content, true).childNodes); return f; }
}
const parent = (n) => n.parentNode ?? faro.fail('InvalidNodeTypeError', "Failed to execute on 'Range': the given Node has no parent.");
faro.constants(Range, { START_TO_START: 0, START_TO_END: 1, END_TO_END: 2, END_TO_START: 3 });
class Selection {
  #r = null; #isBackward = false;
  #set(r, isBackward = false) { this.#r = r; this.#isBackward = isBackward; r ? faro.showSelection(r.startContainer, r.startOffset, r.endContainer, r.endOffset) : faro.showSelection(); faro.queueTask(() => faro.fire(document, 'selectionchange')); }
  get rangeCount() { return this.#r ? 1 : 0; } get isCollapsed() { return !this.#r || this.#r.collapsed; } get type() { return !this.#r ? 'None' : this.#r.collapsed ? 'Caret' : 'Range'; } get direction() { return this.isCollapsed ? 'none' : this.#isBackward ? 'backward' : 'forward'; }
  get anchorNode() { return (this.#isBackward ? this.#r?.endContainer : this.#r?.startContainer) ?? null; } get anchorOffset() { return (this.#isBackward ? this.#r?.endOffset : this.#r?.startOffset) ?? 0; } get focusNode() { return (this.#isBackward ? this.#r?.startContainer : this.#r?.endContainer) ?? null; } get focusOffset() { return (this.#isBackward ? this.#r?.startOffset : this.#r?.endOffset) ?? 0; }
  getRangeAt(i) { return i || !this.#r ? faro.fail('IndexSizeError', `Failed to execute 'getRangeAt' on 'Selection': ${i} is not a valid index.`) : this.#r; }
  addRange(r) { if (!this.#r) this.#set(r); } removeRange(r) { if (r === this.#r) this.#set(null); } removeAllRanges() { if (this.#r) this.#set(null); } empty() { this.removeAllRanges(); }
  collapse(n, o = 0) { if (!n) return this.removeAllRanges(); const r = new Range(); r.setStart(n, o); r.collapse(true); this.#set(r); } setPosition(n, o) { this.collapse(n, o); } collapseToStart() { this.collapse(this.#r.startContainer, this.#r.startOffset); } collapseToEnd() { this.collapse(this.#r.endContainer, this.#r.endOffset); }
  extend(n, o = 0) { this.setBaseAndExtent(this.anchorNode, this.anchorOffset, n, o); } setBaseAndExtent(a, ao, b, bo) { const r = new Range(), back = order(a, ao, b, bo) > 0; if (back) { r.setStart(b, bo); r.setEnd(a, ao); } else { r.setStart(a, ao); r.setEnd(b, bo); } this.#set(r, back); }
  selectAllChildren(n) { const r = new Range(); r.selectNodeContents(n); this.#set(r); } containsNode(n, some = false) { return !!this.#r && (some ? this.#r.intersectsNode(n) : order(n.parentNode, index(n), this.#r.startContainer, this.#r.startOffset) >= 0 && order(n.parentNode, index(n) + 1, this.#r.endContainer, this.#r.endOffset) <= 0); }
  deleteFromDocument() { this.#r?.deleteContents(); } toString() { return this.#r?.toString() ?? ''; } modify() {}
}
const selection = new Selection();

G.getSelection = function getSelection() { return selection; };
expose(AbstractRange, StaticRange, Range, Selection);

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
    const d = { C, name, tag: o?.extends ?? name, connected: own('connectedCallback'), disconnected: own('disconnectedCallback'), adopted: own('adoptedCallback'), changed, observed: changed ? [...(C.observedAttributes ?? [])].map(String) : [] };
    definitions.set(name, d); byClass.set(C, d);
    faro.hasCustoms();
    const visit = (root) => { for (const e of root.querySelectorAll('*')) { if (definitionOf(e) === d) added(e); const s = faro.shadowRoot(e); if (s) visit(s); } };
    visit(document);
    waiting.get(name)?.resolve(C); waiting.delete(name);
  }
  get(name) { return definitions.get(name)?.C; } getName(C) { return byClass.get(C)?.name ?? null; }
  whenDefined(name) { if (definitions.has(name)) return Promise.resolve(definitions.get(name).C); if (!waiting.has(name)) waiting.set(name, Promise.withResolvers()); return waiting.get(name).promise; }
  upgrade(root) { for (const e of [root, ...(root.querySelectorAll?.('*') ?? [])]) if (e.nodeType === 1) upgrade(e); }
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
faro.hook('customRemoved', (e) => { if (inside.delete(e)) upgraded.get(e)?.disconnected?.call(e); });
faro.hook('customAttribute', (e, name, old, value) => { const d = upgraded.get(e) ?? byClass.get(e.constructor); if (d?.changed && d.observed.includes(name)) d.changed.call(e, name, old, value, null); });
faro.hook('customMade', upgrade);

faro.hook('importMap', (source, base) => {
  let map;
  try { map = JSON.parse(source); } catch (e) { faro.report(new TypeError('Failed to parse import map: invalid JSON')); return []; }
  return Object.entries(map?.imports ?? {}).filter(([, v]) => typeof v === 'string').map(([k, v]) => [(k.startsWith('/') || k.startsWith('./') || k.startsWith('../')) ? faro.url(k, base)?.[0] ?? k : k, faro.url(v, base)?.[0] ?? v]);
});
