// Los marcos: lo que se ve de la ventana de otro, los mensajes entre ventanas y a dónde va el teclado.
const G = globalThis, { fire } = faro;

// ---------------------------------------------------------------------- mensajes

faro.hook('message', (list, origin, from) => {
  const [data, ports] = faro.unpack(faro.unflat(list));
  fire(G, 'message', faro.Events.MessageEvent, { data, origin, source: faro.frameWindow(from), ports: Object.freeze(ports) });
});
/** Manda un mensaje a la ventana de un marco. */
const post = (id, message, target, transfer) => {
  const what = "'postMessage' on 'Window'";
  if (typeof target === 'object' && target !== null) { transfer = faro.transferOf(target, what); target = target.targetOrigin ?? '/'; } else transfer = faro.transferOf(transfer, what);
  target = target === undefined ? '/' : String(target);
  if (target !== '*' && target !== '/' && !faro.url(target)) faro.fail('SyntaxError', `Failed to execute ${what}: Invalid target origin '${target}' in a call to 'postMessage'.`);
  faro.post(id, faro.flat(faro.pack(message, what, transfer)), target);
};
let own;
faro.start(() => { [own] = faro.ownFrame(); });
G.postMessage = function postMessage(message, target, transfer) {
  if (!arguments.length) throw new TypeError("Failed to execute 'postMessage' on 'Window': 1 argument required, but only 0 present.");
  post(own, message, target, transfer);
};

// ---------------------------------------------------------------------- ventanas de otro origen

const blocked = (what, key) => faro.fail('SecurityError', `Failed to ${what}Blocked a frame with origin "${faro.origin()}" from accessing a cross-origin frame.`);
const go = (id, url, replaces) => {
  const to = faro.url(String(url), faro.baseUrl())?.[0];
  if (!to) faro.fail('SyntaxError', `Failed to set the 'href' property on 'Location': '${url}' is not a valid URL.`);
  // Ejecutaría algo en un documento que no es de aquí.
  if (!to.startsWith('javascript:')) faro.navigateFrame(id, to, replaces);
};
const remoteLocation = (id) => {
  const replace = function replace(url) { go(id, url, true); }, deny = (k, how) => blocked(`${how} a named property '${String(k)}' ${how === 'read' ? 'from' : 'on'} 'Location': `);
  return new Proxy(Object.create(null), {
    get(t, k) { if (k === 'replace') return replace; if (k === 'then' || k === Symbol.toStringTag || k === Symbol.hasInstance || k === Symbol.isConcatSpreadable) return undefined; return deny(k, 'read'); },
    set(t, k, v) { if (k !== 'href') deny(k, 'set'); go(id, v, false); return true; },
    has(t, k) { return k === 'href' || k === 'replace' || k === 'then' || deny(k, 'read'); },
    getOwnPropertyDescriptor(t, k) { if (k === 'replace') return { value: replace, writable: false, enumerable: false, configurable: true }; if (k === 'href') return { set(v) { go(id, v, false); }, enumerable: false, configurable: true }; return deny(k, 'read'); },
    ownKeys: () => ['href', 'replace'], defineProperty: (t, k) => deny(k, 'set'), deleteProperty: (t, k) => deny(k, 'set'), getPrototypeOf: () => null, setPrototypeOf: (t, p) => p === null, preventExtensions: () => false,
  });
};
const facades = new Map();
faro.hook('remoteWindow', (id) => {
  if (facades.has(id)) return facades.get(id);
  const self = () => faro.frameWindow(id), location = remoteLocation(id);
  const facade = Object.create(null), members = {
    get window() { return self(); }, get self() { return self(); }, get frames() { return self(); },
    get location() { return location; }, set location(v) { go(id, v, false); },
    get closed() { return faro.isClosed(id); }, get length() { return faro.childCount(id); }, get opener() { return null; },
    get top() { return faro.frameWindow(0); }, get parent() { const p = faro.parentOf(id); return p === null ? null : faro.frameWindow(p); },
    postMessage(message, target, transfer) { if (!arguments.length) throw new TypeError("Failed to execute 'postMessage' on 'Window': 1 argument required, but only 0 present."); post(id, message, target, transfer); },
    focus() { faro.focusFrame(id); }, blur() {}, close() {},
  };
  for (const key of Reflect.ownKeys(members)) Object.defineProperty(facade, key, { ...Object.getOwnPropertyDescriptor(members, key), enumerable: false });
  facades.set(id, facade);
  return facade;
});

// ---------------------------------------------------------------------- `<iframe>`

faro.mixin(HTMLIFrameElement.prototype, {
  get contentWindow() { const id = faro.frameOf(this); return id === null ? null : faro.frameWindow(id); },
  get contentDocument() { const id = faro.frameOf(this); return id === null ? null : faro.frameDocument(id); },
  getSVGDocument() { return null; },
});
faro.hook('unload', () => { fire(G, 'pagehide', faro.Events.PageTransitionEvent, { persisted: false }); fire(document, 'visibilitychange'); fire(G, 'unload'); });

// ---------------------------------------------------------------------- teclado

/** El teclado se ha ido a otro marco. */
faro.hook('frameBlur', () => {
  const e = faro.focused();
  // Sigue siendo el que lo tiene en este documento, para cuando se vuelva.
  if (e && e.tagName !== 'IFRAME') { faro.leaving?.(e); fire(e, 'blur', faro.Events.FocusEvent, { composed: true }); fire(e, 'focusout', faro.Events.FocusEvent, { bubbles: true, composed: true }); }
  fire(G, 'blur');
});
/** Se ha ido a uno de los de dentro: aquí, quien lo tiene es su `<iframe>`. */
faro.hook('frameFocus', (id) => { const e = faro.ownerOf(id); if (e && faro.focused() !== e) faro.setFocused(e, false); });
faro.hook('frameEntered', (_, isNew) => {
  if (faro.focused()?.tagName === 'IFRAME') faro.setFocused(null, false);
  fire(G, 'focus');
  const e = faro.focused();
  // Si se ha enfocado mientras tanto, ya se le ha dicho.
  if (!isNew && e) { faro.entering?.(e); fire(e, 'focus', faro.Events.FocusEvent, { composed: true }); fire(e, 'focusin', faro.Events.FocusEvent, { bubbles: true, composed: true }); }
});
