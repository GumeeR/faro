// La pantalla completa (Fullscreen API): qué elementos están, quién puede entrar y qué se cuenta. De la ventana y de los otros documentos de la pestaña se
// encarga Rust (`frames/stage.rs`).
const HTML = 'http://www.w3.org/1999/xhtml', SVG = 'http://www.w3.org/2000/svg';
const WHAT = "Failed to execute 'requestFullscreen' on 'Element': ";

/** Los que están, el último encima. `isOld` si se pidió con los nombres de antes: así se llaman también sus sucesos. */
const stack = [];
/** Lo que espera a entrar, lo que hay que hacer al salir, lo que se contará en el próximo fotograma y el que estaba encima si lo han quitado de la página. */
let asked = [], leaving = [], news = [], lost = null;
const last = () => stack[stack.length - 1]?.e ?? null;

const announce = (e, name, isOld) => { news[news.length] = { e, name: isOld ? 'webkit' + name : name }; faro.oweScreenNews(); };
faro.hook('screenNews', () => {
  const list = news; news = [];
  for (let i = 0; i < list.length; i++) {
    const { e, name } = list[i];
    faro.fire(e.isConnected && e.ownerDocument === document ? e : document, name, Event, { bubbles: true, composed: true });
  }
});

/** Quita uno de los que están. */
const remove = (at) => {
  const { e } = stack[at];
  for (let i = at + 1; i < stack.length; i++) stack[i - 1] = stack[i];
  stack.length--;
  faro.setState(e, 'fullscreen', false); faro.screenAsked(e, false); faro.screenDepth(stack.length);
  if (!e.matches(':popover-open')) faro.lower(e);
  faro.updateBar(e);
};
const put = (e, isOld, isAsked) => {
  // Si ya es el que se ve, no cambia nada y no hay nada que contar.
  if (last() === e) return;
  for (let i = 0; i < stack.length; i++) if (stack[i].e === e) { remove(i); break; }
  const open = faro.popovers();
  for (let i = 0; i < open.length; i++) if (!open[i].contains(e)) faro.togglePopover(open[i], false);
  stack[stack.length] = { e, isOld };
  faro.setState(e, 'fullscreen', true); faro.screenAsked(e, isAsked); faro.screenDepth(stack.length);
  // La página entera ya está debajo de todo lo demás.
  if (e !== document.documentElement) faro.raise(e);
  faro.updateBar(e);
  announce(e, 'fullscreenchange', isOld);
};

/** Por qué no puede entrar un elemento, con las palabras de Chromium y en el mismo orden. */
const obstacle = (e) => {
  const isHtml = e.namespaceURI === HTML;
  if (!isHtml && !(e.namespaceURI === SVG && e.localName === 'svg')) return 'Element is not an HTML or SVG element';
  if (isHtml && e.localName === 'dialog') return 'Dialog elements are invalid';
  if (!e.isConnected) return 'Element is not connected';
  if (!faro.mayFill()) return 'Disallowed by permissions policy';
  if (e.matches(':popover-open')) return 'The element is already open as a Popover, and therefore cannot be opened via the fullscreen API.';
  return faro.canFill() ? '' : 'Fullscreen is not supported';
};
const refuse = (job, why) => { announce(job.e, 'fullscreenerror', job.isOld); job.no(new TypeError(why)); };
const ask = (e, isOld, yes, no) => {
  const job = { e, isOld, yes, no }, why = obstacle(e);
  if (why) return refuse(job, why);
  if (!faro.spendGesture()) {
    faro.log('warn', `${WHAT}API can only be initiated by a user gesture.`);
    // Esto no lo contesta en el acto.
    return void faro.then(Promise.resolve(), () => refuse(job, 'Permissions check failed'));
  }
  asked[asked.length] = job; faro.askScreen();
};
const nothing = () => {};

// La ventana ya está entera. Mientras tanto puede haber cambiado todo.
faro.hook('screenReady', () => {
  const list = asked; asked = [];
  for (let i = 0; i < list.length; i++) {
    const why = list[i].e.ownerDocument === document ? obstacle(list[i].e) : 'Incorrect document';
    if (why) refuse(list[i], why); else asked[asked.length] = list[i];
  }
  return asked.length ? (asked[0].isOld ? 2 : 1) : 0;
});
faro.hook('screenAround', (id, isOld) => { const e = faro.ownerOf(id); if (e) put(e, isOld, false); });
faro.hook('screenOpen', () => {
  const list = asked; asked = [];
  for (let i = 0; i < list.length; i++) { const { e, isOld, yes } = list[i]; put(e, isOld, true); yes(); }
});
faro.hook('screenShut', () => { const list = asked; asked = []; for (let i = 0; i < list.length; i++) refuse(list[i], 'not granted'); });
/** Sale el último que entró, o todos. Sus sucesos llegan después de que se haya ido. */
faro.hook('screenPop', (isAll) => {
  const top = stack[stack.length - 1] ?? lost, list = leaving;
  lost = null; leaving = [];
  if (top) announce(top.e, 'fullscreenchange', top.isOld);
  while (stack.length) { remove(stack.length - 1); if (!isAll) break; }
  for (let i = 0; i < list.length; i++) list[i]();
});
/** Han quitado un elemento de la página. */
faro.screenLost = (e) => {
  for (let i = 0; i < stack.length; i++) {
    if (stack[i].e !== e) continue;
    if (i === stack.length - 1) { faro.leaveScreen(); lost = stack[i]; }
    remove(i);
    return;
  }
};
faro.hook('screenLost', faro.screenLost);
faro.hook('preferred', () => faro.checkMedia());

/** El botón de los controles de un vídeo. */
faro.toggleScreen = (e) => { if (last() === e) faro.leaveScreen(); else ask(e, false, nothing, nothing); };
/** Si está a pantalla completa, o nada si no puede: entonces no lleva el botón. */
faro.screenState = (e) => (e.localName === 'video' && faro.canFill() && faro.mayFill() && !e.controlsList.contains('nofullscreen') ? last() === e : null);

// ---------------------------------------------------------------------- lo que ve la página

/** El que se ve, desde un árbol: si va dentro de uno de sombra que está en él, quien lo lleva. */
const shownIn = (root) => {
  let e = last();
  while (e) { const own = e.getRootNode(); if (own === root) return e; e = faro.isShadow(own) ? own.host : null; }
  return null;
};
const here = (d) => d === document && !faro.isClosed();
/** Se pueden escribir, y no pasa nada. */
const loose = (get) => ({ get, set() {} });
const request = function requestFullscreen() {
  try {
    if (!faro.isElement(this)) throw new TypeError(`${WHAT}Illegal invocation`);
    const o = arguments[0] ?? {};
    if (typeof o !== 'object' && typeof o !== 'function') throw new TypeError(`${WHAT}The provided value is not of type 'FullscreenOptions'.`);
    const bar = o.navigationUI;
    if (bar !== undefined) faro.oneOf(bar, ['auto', 'show', 'hide'], 'FullscreenNavigationUI', `${WHAT}Failed to read the 'navigationUI' property from 'FullscreenOptions': `);
    if (!here(this.ownerDocument)) throw new TypeError(`${WHAT}Document not active`);
    return new Promise((yes, no) => ask(this, false, yes, no));
  } catch (error) { return Promise.reject(error); }
};
const askOld = (e) => { if (here(e.ownerDocument)) ask(e, true, nothing, nothing); };
const exitOld = (d) => { if (here(d) && stack.length) faro.leaveScreen(); };
const EVENTS = ['fullscreenchange', 'fullscreenerror', 'webkitfullscreenchange', 'webkitfullscreenerror'];
faro.mixin(Element.prototype, {
  requestFullscreen: request,
  webkitRequestFullScreen() { askOld(this); }, webkitRequestFullscreen() { askOld(this); },
});
faro.handlers(Element.prototype, EVENTS);
faro.mixin(Document.prototype, {
  exitFullscreen() {
    if (!here(this) || !stack.length) return Promise.reject(new TypeError("Failed to execute 'exitFullscreen' on 'Document': Document not active"));
    return new Promise((yes) => { leaving[leaving.length] = yes; faro.leaveScreen(); });
  },
  get webkitIsFullScreen() { return here(this) && stack.length > 0; },
  get webkitCurrentFullScreenElement() { return this.fullscreenElement; }, get webkitFullscreenElement() { return this.fullscreenElement; },
  get webkitFullscreenEnabled() { return this.fullscreenEnabled; },
  webkitCancelFullScreen() { exitOld(this); }, webkitExitFullscreen() { exitOld(this); },
});
faro.properties(Document.prototype, {
  fullscreenEnabled: loose(function () { return here(this) && faro.canFill() && faro.mayFill(); }),
  fullscreen: loose(function () { return here(this) && stack.length > 0; }),
  fullscreenElement: loose(function () { return here(this) ? shownIn(document) : null; }),
});
faro.handlers(Document.prototype, EVENTS);
faro.properties(ShadowRoot.prototype, { fullscreenElement: loose(function () { return shownIn(this); }) });
