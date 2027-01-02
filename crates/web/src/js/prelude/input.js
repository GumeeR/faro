// Lo que hace la persona: el ratón, el teclado y la edición de texto. Quien enseña la página lo cuenta con los avisos `mouse`, `wheel`, `key`, `text` y `edit`.
const G = globalThis, { fire, focus, under, scrollFrom } = faro, { StaticRange } = G;

const up = (e) => e.assignedSlot ?? e.parentElement ?? (faro.isShadow(e.getRootNode()) ? e.getRootNode().host : null);
const chain = (e) => { const out = []; for (; e; e = up(e)) out.push(e); return out; };
const SHIFT = 1, CONTROL = 2, ALT = 4, META = 8;
const flags = (m) => ({ shiftKey: !!(m & SHIFT), ctrlKey: !!(m & CONTROL), altKey: !!(m & ALT), metaKey: !!(m & META) });
const isField = (e) => !!e && faro.isTextField(e);
const canWrite = (e) => isField(e) && !e.readOnly && !e.matches(':disabled');
const isEditable = (e) => faro.isElement(e) && e.isContentEditable;

// ---------------------------------------------------------------------- listas de opciones a la vista

// Como en Chromium: lo que va de `anchor` a `end` queda como diga `on`; fuera, con lo que había en `before` o sin nada.
const isList = (e) => !!e && e.tagName === 'SELECT' && (e.multiple || e.size > 1);
const lists = new WeakMap();
const listState = (s) => lists.get(s) ?? lists.set(s, { anchor: null, end: null, on: true, before: new Set(), sent: '', typed: '', when: 0 }).get(s);
const pickable = (o) => !o.matches(':disabled') && faro.isRendered(o);
const marks = (s) => [...s.options].map((o) => +o.selected).join('');
/** `input` y `change`, si lo elegido ya no es lo de antes. */
const flush = (s) => { const st = listState(s), now = marks(s); if (now !== st.sent) { st.sent = now; faro.changed(s); } };
const spread = (s, drops) => {
  const st = listState(s), all = [...s.options], a = all.indexOf(st.anchor), b = all.indexOf(st.end), low = Math.min(a, b), high = Math.max(a, b);
  all.forEach((o, i) => {
    if (!pickable(o)) return;
    const want = i >= low && i <= high ? st.on : !drops && st.before.has(o);
    if (o.selected !== want) faro.setChecked(o, want);
  });
  if (st.end) faro.revealOption(s, st.end);
};
/** Elige una sola. */
const only = (s, o) => { Object.assign(listState(s), { anchor: o, end: o, on: true, before: new Set() }); spread(s, true); };
/** Un guion ha elegido una: se ve, y desde ella se sigue. Con varias, `option.selected` no cambia por dónde se va. */
faro.picked = (s, o, keepsPlace) => {
  if (!isList(s)) return;
  if (!keepsPlace) Object.assign(listState(s), { anchor: o, end: o, on: true, before: new Set() });
  faro.revealOption(s, o);
};
/** Han bajado el botón sobre una opción. Devuelve el arrastre que empieza. */
const listDown = (s, o, m) => {
  const st = listState(s);
  st.sent = marks(s);
  if (!o || !pickable(o)) return null;
  const extends_ = s.multiple && !!(m & SHIFT), toggles = s.multiple && !extends_ && !!(m & (META | CONTROL));
  const from = extends_ ? st.anchor ?? st.end ?? s.selectedOptions[0] ?? o : o;
  Object.assign(st, { anchor: from, end: o, on: !(toggles && o.selected), before: new Set(toggles ? s.selectedOptions : []) });
  spread(s, !toggles);
  return { kind: 'list', e: s, toggles };
};
const listDrag = (drag, e, y) => {
  const s = drag.e, st = listState(s);
  let o = e.closest('option');
  // Arrastrando por encima o por debajo se sigue de una en una.
  if (o?.closest('select') !== s) {
    const [, top, , height] = faro.rect(s), by = y < top ? -1 : y > top + height ? 1 : 0, all = [...s.options].filter(pickable);
    o = by ? all[all.indexOf(st.end) + by] : null;
  }
  if (!o || o === st.end) return;
  st.end = o;
  if (!s.multiple) st.anchor = o;
  spread(s, !drag.toggles);
};
/** La que se toma como actual al moverse con el teclado. */
const current = (s) => { const st = listState(s); return s.multiple ? st.end ?? s.selectedOptions[s.selectedOptions.length - 1] : s.selectedOptions[0] ?? st.end; };
const listKey = (s, key, m) => {
  const isMove = ['ArrowUp', 'ArrowDown', 'Home', 'End', 'PageUp', 'PageDown'].includes(key);
  // El espacio no desplaza la página: se busca con él.
  if (key === ' ') return false;
  if (key === 'Enter') { submitFrom(s); return true; }
  if (!isMove) return undefined;
  if (m & META) return true;
  // Las páginas cuentan también los títulos de los grupos.
  const rows = [...s.querySelectorAll('option, optgroup, hr')].filter(faro.isRendered), from = current(s), at = rows.indexOf(from);
  const page = Math.max((s.size || 4) - 1, 1), isBack = key === 'ArrowUp' || key === 'PageUp' || key === 'End';
  let i = key === 'Home' ? -1 : key === 'End' || (isBack && at < 0) ? rows.length : at, left = key.startsWith('Page') ? page : 1, next = null;
  for (i += isBack ? -1 : 1; i >= 0 && i < rows.length; i += isBack ? -1 : 1) {
    left--;
    if (rows[i].tagName === 'OPTION' && !rows[i].matches(':disabled')) { next = rows[i]; if (left <= 0) break; }
  }
  if (!next) return true;
  const st = listState(s);
  st.sent = marks(s);
  if (s.multiple && m & SHIFT) {
    if (!st.anchor) Object.assign(st, { anchor: from ?? next, before: new Set(s.selectedOptions) });
    Object.assign(st, { end: next, on: true });
    spread(s, false);
  } else only(s, next);
  flush(s);
  return true;
};
/** Escribir busca: la misma letra repetida va pasando por las que empiezan por ella. */
const listType = (s, text) => {
  const st = listState(s), now = performance.now();
  st.typed = (now - st.when > 1000 ? '' : st.typed) + text.toLowerCase();
  st.when = now;
  const isRepeated = [...st.typed].every((c) => c === st.typed[0]), wanted = isRepeated ? st.typed[0] : st.typed;
  const all = [...s.options], at = all.indexOf(current(s)), from = isRepeated ? at + 1 : Math.max(at, 0);
  const found = all.map((_, i) => all[(from + i) % all.length]).find((o) => pickable(o) && o.label.trimStart().toLowerCase().startsWith(wanted));
  if (!found) return;
  st.sent = marks(s);
  only(s, found);
  flush(s);
};
const listAll = (s) => {
  const all = [...s.options].filter(pickable);
  if (!s.multiple || !all.length) return;
  const st = listState(s);
  st.sent = marks(s);
  Object.assign(st, { anchor: all[0], end: all[all.length - 1], on: true, before: new Set() });
  spread(s, true);
  flush(s);
};
/** Lo desactivado de una lista no se entera de los botones del ratón. */
const isMute = (e) => { const s = e.closest('select'); return isList(s) && (s.matches(':disabled') || e.matches(':disabled')); };

// ---------------------------------------------------------------------- ratón

/** Lo que hay bajo el ratón, si sigue existiendo. */
let overRef = null;
const overNow = () => overRef?.deref() ?? null;
let pressed = null, held = 0, at = [0, 0], drag = null, clicks = 0;
const mouse = (target, name, more = {}, init) => {
  const [x, y] = at, own = { bubbles: true, cancelable: true, composed: true, view: faro.view(), clientX: x, clientY: y, screenX: x, screenY: y, buttons: held, ...init, ...more };
  const isPointer = name.startsWith('pointer') || name.endsWith('click') || name === 'contextmenu';
  return fire(target, name, isPointer ? PointerEvent : MouseEvent, isPointer ? { pointerId: 1, pointerType: 'mouse', isPrimary: true, pressure: held ? 0.5 : 0, ...own } : own);
};
const enter = (e, init) => {
  const old = overNow();
  if (e === old) return;
  const before = old?.isConnected ? chain(old) : [], after = chain(e);
  overRef = new WeakRef(e);
  for (const n of before) if (!after.includes(n)) faro.setState(n, 'hover', false);
  for (const n of after) if (!before.includes(n)) faro.setState(n, 'hover', true);
  for (const kind of ['pointer', 'mouse']) {
    const once = { bubbles: false, cancelable: false, composed: false };
    if (before.length) { mouse(old, kind + 'out', { relatedTarget: e }, init); for (const n of before) if (!after.includes(n)) mouse(n, kind + 'leave', { ...once, relatedTarget: e }, init); }
    mouse(e, kind + 'over', { relatedTarget: old }, init);
    for (const n of after.reverse()) if (!before.includes(n)) mouse(n, kind + 'enter', { ...once, relatedTarget: old }, init);
    after.reverse();
  }
};
const activate = (e, on) => { for (const n of chain(e)) faro.setState(n, 'active', on); };
const { controls } = faro, { slide } = controls;

const down = (e, x, y, m) => {
  // Lo que hace pulsar si nadie lo impide: dar el foco, poner el cursor y empezar a seleccionar.
  const label = e.closest('label');
  let to = null;
  faro.setHand(true);
  for (const n of chain(e)) if ((to = faro.focusTarget(n))) break;
  if (to || !label) focus(to);
  if (!to) faro.setTabStart(e);
  if (!to?.closest?.('[popover]')) for (const p of faro.popovers()) if (!p.contains(e) && !e.closest('[popovertarget]')) faro.togglePopover(p, false);
  if (faro.mediaMouse('down', e, x, y)) return;
  const list = e.closest('select');
  if (isList(list)) { if (!list.matches(':disabled')) drag = listDown(list, e.closest('option'), m); return; }
  const done = controls.down(e, x, y);
  if (done) { if (done.kind) drag = done; return; }
  if (isField(e)) {
    if (e.hasAttribute('list')) controls.suggest(e, faro.isOnListButton(e, x, y));
    const offset = faro.fieldAt(e, x, y);
    if (clicks === 1) place(e, offset, !!(m & SHIFT)); else if (clicks === 2) { const v = e.value; select(e, faro.boundary(v, offset, -1, 'word', true), faro.boundary(v, offset, 1, 'word', true)); } else select(e, 0, e.value.length);
    drag = { kind: 'field', e };
    return;
  }
  if (e.tagName === 'SELECT' && !e.matches(':disabled')) { faro.openSelect(e); return; }
  if (e.closest('button, input, select, summary')) return;
  const spot = faro.textAt(x, y), selection = faro.wholeSelection;
  if (!spot || getComputedStyle(e).userSelect === 'none') { if (!(m & SHIFT)) selection.removeAllRanges(); return; }
  const [node, offset] = spot;
  if (m & SHIFT && selection.anchorNode) selection.extend(node, offset);
  else if (clicks === 2) selection.setBaseAndExtent(node, faro.boundary(node.data, offset, -1, 'word', true), node, faro.boundary(node.data, offset, 1, 'word', true));
  else if (clicks >= 3) { let b = node.parentElement; while (b && getComputedStyle(b).display.startsWith('inline')) b = b.parentElement; selection.selectAllChildren(b ?? node.parentElement); } else selection.collapse(node, offset);
  drag = { kind: 'text' };
};
const common = (a, b) => { const all = chain(a); return chain(b).find((e) => all.includes(e)) ?? null; };

faro.hook('mouse', (kind, x, y, button, m, count) => {
  if (!document.documentElement) return false;
  at = [x, y];
  const init = { ...flags(m), button };
  if (kind === 'leave') { const old = overNow(); if (old?.isConnected) { for (const n of chain(old)) faro.setState(n, 'hover', false); mouse(old, 'pointerout', {}, init); mouse(old, 'mouseout', {}, init); } overRef = null; return false; }
  const e = under(x, y);
  enter(e, init);
  // Va para uno de los marcos de dentro: aquí solo se sabe que está encima de su `<iframe>`.
  if (kind === 'enter') return false;
  const target = faro.captured?.isConnected ? faro.captured : e;
  if (kind === 'move') {
    faro.mediaMouse('move', e, x, y);
    mouse(target, 'pointermove', { button: -1 }, init); mouse(target, 'mousemove', { button: 0 }, init);
    if (drag?.kind === 'field' && drag.e.isConnected) { faro.dragged = true; place(drag.e, faro.fieldAt(drag.e, x, y), true); } else if (drag?.kind === 'list' && drag.e.isConnected) listDrag(drag, e, y); else if (drag?.kind === 'range') drag.changed = slide(drag.e, x, y) || drag.changed; else if (drag?.kind === 'text') { const spot = faro.textAt(x, y), s = faro.wholeSelection; if (spot && s.anchorNode && s.anchorNode.getRootNode() === spot[0].getRootNode()) s.extend(...spot); }
    return false;
  }
  if (kind === 'down') {
    held |= [1, 4, 2][button]; clicks = count; pressed = e;
    faro.gesture();
    if (!isField(e)) controls.hide();
    if (button === 0) activate(e, true);
    const detail = { detail: count }, isFree = mouse(target, 'pointerdown', {}, init) & (isMute(e) || mouse(target, 'mousedown', detail, init));
    if (isFree && button === 0 && e.isConnected) down(e, x, y, m);
    if (button === 2) return !mouse(e, 'contextmenu', {}, init);
    return !isFree;
  }
  held &= ~[1, 4, 2][button];
  const from = pressed; pressed = null;
  if (button === 0 && from) activate(from, false);
  mouse(target, 'pointerup', {}, init);
  if (!isMute(target)) mouse(target, 'mouseup', { detail: count }, init);
  faro.captured = null;
  if (button === 0) faro.mediaMouse('up', e, x, y);
  if (drag) { const d = drag; drag = null; if (d.kind === 'range' && d.changed) fire(d.e, 'change', Event, { bubbles: true }); if (d.kind === 'list') flush(d.e); }
  const both = from?.isConnected && e.isConnected ? common(from, e) : null;
  if (!both) return false;
  // Los controles desactivados no reciben clics.
  if (both.closest('button, input, select, textarea')?.matches(':disabled') || isMute(both)) return false;
  if (button !== 0) { const isFree = mouse(both, 'auxclick', { detail: count }, init), a = both.closest('a[href]'); if (isFree && button === 1 && a) faro.follow(a, { button: 1 }); return !isFree; }
  const wasFree = mouse(both, 'click', { detail: count }, init);
  if (count === 2) mouse(both, 'dblclick', { detail: 2 }, init);
  return !wasFree;
});

/** La rueda. Aquí solo se cuenta: lo que se mueve se decide fuera. No hay `target` si la oye un marco de dentro. Devuelve si la han parado. */
faro.hook('wheel', (target, x, y, dx, dy, across, down, m, cancelable) => {
  at = [x, y];
  // Lo que se propone está pegado al campo, que ahora se va a mover.
  controls.hide();
  return target !== null && !fire(target, 'wheel', WheelEvent, { bubbles: true, cancelable, composed: true, view: faro.view(), clientX: x, clientY: y, deltaX: dx, deltaY: dy, wheelDeltaX: -120 * across, wheelDeltaY: -120 * down, buttons: held, ...flags(m) });
});
faro.hook('cursor', () => {
  const over = overNow();
  if (!over?.isConnected) return 'default';
  const own = getComputedStyle(over).cursor.split(',').at(-1).trim();
  if (own !== 'auto') return own;
  if (isField(over)) return 'text';
  return !over.closest('button, input, select, summary, label') && getComputedStyle(over).userSelect !== 'none' && faro.isOverText(...at) ? 'text' : 'default';
});
/** El enlace que hay bajo el ratón. */
faro.hook('link', () => { const over = overNow(), a = over?.isConnected && chain(over).find((e) => (e.tagName === 'A' || e.tagName === 'a') && e.hasAttribute('href')); return a ? faro.url((a.getAttribute('href') ?? '').trim(), faro.baseUrl())?.[0] ?? null : null; });
/** La imagen que hay bajo el ratón. */
faro.hook('picture', () => { const over = overNow(); return over?.isConnected && over.tagName === 'IMG' ? over.currentSrc : null; });

// ---------------------------------------------------------------------- campos de texto

const textOf = (e) => (e.type === 'number' ? faro.typed(e) : e.value);
const { span } = faro, history = new WeakMap(), columns = new WeakMap();
/** Lo que se está haciendo lo ha mandado `execCommand`, que como en Chromium no avisa con `beforeinput`. */
let isOrdered = false;
/** Lo que elige la persona. El suceso `select` sale solo si queda algo elegido. */
const select = (e, anchor, caret, way) => { const isNew = faro.choose(e, anchor, caret, way); faro.showCaret(e, caret); if (isNew && anchor !== caret) fire(e, 'select', Event, { bubbles: true }); };
/** Lleva el cursor a un sitio, estirando lo elegido o sin nada elegido. Con el teclado se sabe hacia dónde. */
const place = (e, offset, extends_ = false, isAimed = false) => { const from = extends_ ? span(e)[0] : offset; select(e, from, offset, extends_ && isAimed ? (offset < from ? 'backward' : 'forward') : 'none'); };
const change = (e, inputType, text, from, to, data = text) => {
  if (!isOrdered && !fire(e, 'beforeinput', InputEvent, { bubbles: true, cancelable: true, composed: true, inputType, data })) return;
  const v = textOf(e), limit = e.maxLength;
  if (limit >= 0 && text) text = text.slice(0, Math.max(0, limit - (v.length - (to - from))));
  if (e.tagName === 'INPUT') text = text.split('\r').join('').split('\n').join(e.type === 'search' || e.type === 'text' ? ' ' : '');
  if (e.type === 'number') text = [...text].filter((c) => '0123456789.,-+eE'.includes(c)).join('').split(',').join('.');
  if (!text && from === to) return;
  if (inputType !== 'historyUndo' && inputType !== 'historyRedo') {
    const h = history.get(e) ?? history.set(e, { undo: [], redo: [] }).get(e), last = h.undo.at(-1);
    // Lo que se escribe seguido se deshace de una vez.
    if (!(last && inputType === 'insertText' && last.type === inputType && last.end === from && from === to && text !== ' ')) h.undo.push({ value: v, from, to, type: inputType, end: 0 });
    h.undo.at(-1).end = from + text.length; h.redo = [];
    if (h.undo.length > 200) h.undo.shift();
  }
  const typed = v.slice(0, from) + text + v.slice(to);
  e.type === 'number' ? faro.typeNumber(e, typed) : faro.setValue(e, typed);
  select(e, from + text.length, from + text.length);
  fire(e, 'input', InputEvent, { bubbles: true, composed: true, inputType, data });
  if (e.hasAttribute('list') && faro.focused() === e) controls.suggest(e);
};
// Lo que la persona ha cambiado en esta página, para no soltarla si se perdería.
const touched = new faro.LooseMap();
for (const name of ['input', 'change']) G.addEventListener(name, (event) => {
  const e = event.composedPath()[0];
  if (event.isTrusted) touched.set(e);
}, true);
/** Verdadero si aún hay algo puesto por la persona que no está ni en la página original ni en su dirección. */
const isUnsent = (e) => {
  if (!e.isConnected) return false;
  if (e.localName === 'select') return [...e.options].some((o) => o.selected !== o.defaultSelected && (o.defaultSelected || o.index > 0));
  if (e.localName !== 'input' && e.localName !== 'textarea') return e.isContentEditable && e.textContent.trim() !== '';
  if (e.type === 'checkbox' || e.type === 'radio') return e.checked !== e.defaultChecked;
  const text = e.value.trim();
  // Lo que se ha buscado suele estar en la dirección.
  return text !== '' && text !== e.defaultValue.trim() && (e.type === 'password' || ![...new URLSearchParams(location.search).values()].some((v) => v.trim() === text));
};
faro.hook('isWriting', () => [...touched].some(([e]) => isUnsent(e)));
const insert = (e, text, type = 'insertText') => { const [a, b] = span(e); change(e, type, text, Math.min(a, b), Math.max(a, b), type === 'insertLineBreak' ? null : text); };
const revert = (e, isRedo) => {
  const h = history.get(e), step = h?.[isRedo ? 'redo' : 'undo'].pop();
  if (!step) return;
  h[isRedo ? 'undo' : 'redo'].push({ value: textOf(e), from: span(e)[0], to: span(e)[1], type: '', end: 0 });
  faro.setValue(e, step.value); select(e, step.from, step.to);
  fire(e, 'input', InputEvent, { bubbles: true, composed: true, inputType: isRedo ? 'historyRedo' : 'historyUndo', data: null });
};
/** A dónde lleva una tecla de movimiento desde una posición. */
const move = (e, caret, key, m) => {
  const v = textOf(e), isBack = key === 'ArrowLeft' || key === 'Backspace', line = (dir) => { if (e.tagName !== 'TEXTAREA') return dir < 0 ? 0 : v.length; if (dir < 0) return v.lastIndexOf('\n', caret - 1) + 1; const n = v.indexOf('\n', caret); return n < 0 ? v.length : n; };
  switch (key) {
    case 'ArrowLeft': case 'ArrowRight': case 'Backspace': case 'Delete': return m & META ? line(isBack ? -1 : 1) : faro.boundary(v, caret, isBack ? -1 : 1, m & ALT ? 'word' : 'char');
    case 'Home': return line(-1); case 'End': return line(1);
    default: {
      const isUp = key === 'ArrowUp' || key === 'PageUp', page = key.startsWith('Page') ? 10 : 1;
      if (e.tagName !== 'TEXTAREA' || m & META) return isUp ? 0 : v.length;
      const [x, y, , h] = faro.caretRect(e, caret), column = columns.get(e) ?? x, to = y + h / 2 + (isUp ? -h : h) * page;
      columns.set(e, column);
      const next = faro.fieldAt(e, column, to), [, ny] = faro.caretRect(e, next);
      return Math.abs(ny - y) < h / 2 ? (isUp ? 0 : v.length) : next;
    }
  }
};
const MOVES = ['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown', 'Home', 'End', 'PageUp', 'PageDown'];
const fieldKey = (e, key, m) => {
  const [anchor, caret] = span(e);
  if (key !== 'ArrowUp' && key !== 'ArrowDown') columns.delete(e);
  if (e.type === 'number' && (key === 'ArrowUp' || key === 'ArrowDown') && canWrite(e)) {
    const to = faro.walk(e, key === 'ArrowUp' ? 1 : -1);
    if (to !== null && to !== e.value) { faro.setValue(e, to); faro.changed(e); faro.noteValue(e); valueNotes.set(e, e.value); }
    select(e, 0, textOf(e).length);
    return true;
  }
  if (MOVES.includes(key)) {
    // Sin ⇧, moverse con algo seleccionado lleva a uno de sus extremos.
    if (anchor !== caret && !(m & SHIFT) && !(m & (ALT | META)) && (key === 'ArrowLeft' || key === 'ArrowRight')) place(e, key === 'ArrowLeft' ? Math.min(anchor, caret) : Math.max(anchor, caret)); else place(e, move(e, caret, key, m), !!(m & SHIFT), true);
    return true;
  }
  if (!canWrite(e)) return false;
  if (key === 'Backspace' || key === 'Delete') {
    const to = anchor !== caret ? anchor : move(e, caret, key, m);
    change(e, key === 'Delete' ? 'deleteContentForward' : m & ALT ? 'deleteWordBackward' : 'deleteContentBackward', '', Math.min(caret, to), Math.max(caret, to), null);
    return true;
  }
  if (key === 'Enter' && e.tagName === 'TEXTAREA') { insert(e, '\n', 'insertLineBreak'); return true; }
  return false;
};

// ---------------------------------------------------------------------- contenteditable

/** Un rango fijo de un nodo a otro, o dentro de uno. */
const stretch = (startContainer, startOffset, endContainer = startContainer, endOffset = startOffset) => new StaticRange({ startContainer, startOffset, endContainer, endOffset });
const stretchOf = (r) => stretch(r.startContainer, r.startOffset, r.endContainer, r.endOffset);
/** `beforeinput` en un texto editable, con lo que va a cambiar. Devuelve si nadie lo impide. */
const beforeEdit = (host, about, range) => {
  if (isOrdered) return true;
  const event = new InputEvent('beforeinput', about);
  if (range) faro.targetRanges(event, [range]);
  return faro.dispatch(host, event);
};
const SOLID = ['BR', 'HR', 'IMG', 'TABLE', 'INPUT', 'BUTTON', 'SELECT', 'TEXTAREA', 'VIDEO', 'AUDIO', 'CANVAS', 'IFRAME', 'OBJECT', 'EMBED', 'svg', 'math'];
const rich = {
  /** Pone el cursor delante de lo primero que se ve, salvo que ya esté en algún sitio de dentro. */
  enter(host) {
    const s = faro.wholeSelection, r = s.rangeCount && !faro.isInField() ? s.getRangeAt(0) : null;
    if (r && (host.contains(r.startContainer) || host.contains(r.endContainer))) return;
    const w = document.createTreeWalker(host, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT);
    for (let n = w.nextNode(); n; n = w.nextNode()) {
      const up = n.parentNode;
      if (n.nodeType === 1) { if (SOLID.includes(n.tagName) || n.getAttribute('contenteditable') === 'false') return s.collapse(up, [...up.childNodes].indexOf(n)); continue; }
      const at = getComputedStyle(up).whiteSpace.startsWith('pre') ? 0 : n.data.length - n.data.trimStart().length;
      if (at < n.data.length) return s.collapse(n, at);
    }
    s.collapse(host, 0);
  },
  range() { const s = faro.wholeSelection; return s.rangeCount && isEditable(s.anchorNode.nodeType === 1 ? s.anchorNode : s.anchorNode.parentElement) ? s.getRangeAt(0) : null; },
  edit(host, inputType, data, work, range = this.range()) { if (beforeEdit(host, { bubbles: true, cancelable: true, composed: true, inputType, data }, range && stretchOf(range))) { work(); fire(host, 'input', InputEvent, { bubbles: true, composed: true, inputType, data }); } },
  insert(host, text) {
    let r = this.range(); const s = faro.wholeSelection;
    if (!r) { s.selectAllChildren(host); s.collapseToEnd(); r = s.getRangeAt(0); }
    this.edit(host, 'insertText', text, () => {
      if (!r.collapsed) r.deleteContents();
      let n = r.startContainer, o = r.startOffset;
      if (n.nodeType !== 3) { const t = document.createTextNode(''); r.insertNode(t); n = t; o = 0; }
      n.insertData(o, text); s.collapse(n, o + text.length);
    });
  },
  key(host, key, m) {
    const r = this.range(), s = faro.wholeSelection;
    if (!r) return false;
    const n = s.focusNode, o = s.focusOffset;
    if (key === 'Enter') { this.edit(host, 'insertLineBreak', null, () => { if (!r.collapsed) r.deleteContents(); const b = document.createElement('br'); r.insertNode(b); const isLast = !b.nextSibling || (b.nextSibling.nodeType === 3 && !b.nextSibling.data && !b.nextSibling.nextSibling); if (isLast) b.after(document.createElement('br')); s.collapse(b.parentNode, [...b.parentNode.childNodes].indexOf(b) + 1); }); return true; }
    if (key === 'Backspace' || key === 'Delete' || key === 'ArrowLeft' || key === 'ArrowRight') {
      const isBack = key === 'Backspace' || key === 'ArrowLeft', isDelete = key === 'Backspace' || key === 'Delete';
      if (isDelete && !r.collapsed) { this.edit(host, isBack ? 'deleteContentBackward' : 'deleteContentForward', null, () => r.deleteContents()); return true; }
      let node = n, offset = o;
      if (node.nodeType !== 3 || (isBack ? !offset : offset === node.length)) {
        const w = document.createTreeWalker(host, NodeFilter.SHOW_TEXT); w.currentNode = node.nodeType === 3 ? node : node.childNodes[offset] ?? node; node = isBack ? w.previousNode() : w.nextNode(); if (!node) return true; offset = isBack ? node.length : 0;
      }
      const to = faro.boundary(node.data, offset, isBack ? -1 : 1, m & ALT ? 'word' : 'char');
      if (isDelete) this.edit(host, isBack ? 'deleteContentBackward' : 'deleteContentForward', null, () => { node.deleteData(Math.min(offset, to), Math.abs(to - offset)); s.collapse(node, Math.min(offset, to)); }, stretch(node, Math.min(offset, to), node, Math.max(offset, to))); else if (m & SHIFT) s.extend(node, to); else s.collapse(node, to);
      return true;
    }
    return false;
  },
};

// ---------------------------------------------------------------------- composición

/** Lo que se está componiendo: un acento que espera su letra, o una palabra en un idioma que se escribe con varias teclas. */
let composition = null;
const composed = (name, data) => fire(composition.e, name, faro.Events.CompositionEvent, { bubbles: true, cancelable: true, composed: true, view: faro.view(), data });
/** Dónde se compone en un texto con formato: un nodo de texto, con lo que hubiera seleccionado ya quitado. */
const richPlace = (host) => {
  const s = faro.wholeSelection;
  let r = rich.range();
  if (!r) { s.selectAllChildren(host); s.collapseToEnd(); r = s.getRangeAt(0); }
  if (!r.collapsed) r.deleteContents();
  let node = r.startContainer, from = r.startOffset;
  if (node.nodeType !== 3) { const t = document.createTextNode(''); r.insertNode(t); node = t; from = 0; }
  return { node, from };
};
const begin = (e) => {
  if (canWrite(e)) {
    const [a, b] = span(e), from = Math.min(a, b), to = Math.max(a, b), value = textOf(e);
    composition = { e, node: null, from, length: to - from, text: '' };
    const h = history.get(e) ?? history.set(e, { undo: [], redo: [] }).get(e);
    h.undo.push({ value, from: a, to: b, type: 'insertCompositionText', end: 0 }); h.redo = [];
    if (h.undo.length > 200) h.undo.shift();
    composed('compositionstart', value.slice(from, to));
  } else if (isEditable(e)) {
    composition = { e, node: undefined, from: 0, length: 0, text: '' };
    composed('compositionstart', faro.pickedText(true));
  }
  return !!composition;
};
/** Cambia lo que se está componiendo. `isFinal` es que ya está hecho; vacío, que se ha dejado. */
const compose = (text, isFinal) => {
  if (!composition && (!text || !begin(target()))) return false;
  let c = composition;
  if (!c) return true;
  if (c.node === undefined) Object.assign(c, richPlace(c.e));
  const mark = () => { if (c.node) faro.wholeSelection.setBaseAndExtent(c.node, c.from, c.node, c.from + c.length); else faro.setSelection(c.e, c.from, c.from + c.length); };
  if (c.length) mark();
  composed('compositionupdate', text);
  if (composition !== c) return true;
  const about = { bubbles: true, composed: true, inputType: 'insertCompositionText', data: text, isComposing: true };
  beforeEdit(c.e, about, c.node ? stretch(c.node, c.from, c.node, c.from + c.length) : null);
  // Quien escucha ha podido quitar el campo, o cambiar lo que había.
  if (composition !== c || !c.e.isConnected) { settle(c.e); return true; }
  const isEnd = isFinal || !text;
  if (c.node) {
    const from = Math.min(c.from, c.node.length);
    c.node.replaceData(from, c.length, text); c.from = from; c.length = text.length;
    faro.wholeSelection.collapse(c.node, from + text.length);
  } else {
    const v = textOf(c.e), limit = c.e.maxLength, from = Math.min(c.from, v.length);
    let own = text;
    if (isEnd && c.e.type === 'number') own = [...own].filter((x) => '0123456789.-+eE'.includes(x)).join('');
    if (isEnd && limit >= 0) own = own.slice(0, Math.max(0, limit - (v.length - c.length)));
    const typed = v.slice(0, from) + own + v.slice(from + c.length);
    c.e.type === 'number' ? faro.typeNumber(c.e, typed) : faro.setValue(c.e, typed);
    c.from = from; c.length = own.length;
    select(c.e, from + own.length, from + own.length);
  }
  c.text = text;
  faro.setComposing(c.node ?? c.e, c.from, isEnd ? c.from : c.from + c.length);
  fire(c.e, 'input', InputEvent, about);
  if (isEnd && composition === c) finish();
  if (!c.node && c.e.hasAttribute('list') && faro.focused() === c.e) controls.suggest(c.e);
  return true;
};
const finish = () => { composed('compositionend', composition.text); composition = null; faro.setComposing(); };
/** Deja como esté lo que se estuviera componiendo en un sitio. */
const settle = (e) => { if (composition?.e === e) finish(); };
faro.settle = settle;
faro.hook('settle', () => { if (composition) finish(); });
faro.hook('compose', (text) => !!document.documentElement && compose(text, false));

// ---------------------------------------------------------------------- teclado

const CODES = { Backspace: 8, Tab: 9, Enter: 13, Shift: 16, Control: 17, Alt: 18, Escape: 27, ' ': 32, PageUp: 33, PageDown: 34, End: 35, Home: 36, ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40, Delete: 46, Meta: 91, ';': 186, '=': 187, ',': 188, '-': 189, '.': 190, '/': 191 };
const codeOf = (key, code) => CODES[key] ?? (key.length === 1 ? (code.startsWith('Key') ? code.charCodeAt(3) : code.startsWith('Digit') ? code.charCodeAt(5) : key.toUpperCase().charCodeAt(0)) : key[0] === 'F' ? 111 + parseInt(key.slice(1), 10) : 0);
let isSwallowed = false;
const target = () => { const e = faro.focused(); return e?.isConnected ? e : faro.modal() ?? document.body ?? document.documentElement; };
/**
 * Por dónde pasa el tabulador, en orden. Lo de dentro de un componente y lo que enseña un hueco van juntos, donde están su anfitrión y el hueco, y sus `tabindex` solo se comparan
 * entre ellos. `from` es de donde se sale: aunque ahí no se pare, está en la lista, al lado del que le toca.
 */
const stops = (tops, from, isBack) => {
  const groups = [];
  let skipped = null, loose = null;
  for (const e of tops.flatMap((top) => [...(faro.isElement(top) ? [top] : []), ...top.querySelectorAll('*')])) {
    if (skipped?.contains(e)) continue;
    const root = faro.shadowRoot(e), shown = !root && e.tagName === 'SLOT' ? faro.assigned(e).filter(faro.isElement) : [], index = parseInt(e.getAttribute('tabindex'), 10) || 0;
    skipped = root || shown.length ? e : null;
    const isStop = index >= 0 && faro.isFocusable(e) && !root?.delegatesFocus && !(e.type === 'radio' && !e.checked && faro.radioGroup(e).some((o) => o.checked && o !== e));
    const isIn = root ? index >= 0 : isStop || shown.length;
    const list = [...(isStop || e === from ? [e] : []), ...(root ? stops([root], from, isBack) : shown.length ? stops(shown, from, isBack) : [])];
    if (!list.length || !isIn && !list.includes(from)) continue;
    const group = { index: Math.max(index, 0), list, before: groups.at(-1) };
    if (loose && !loose.after) loose.after = group;
    if (!isIn) loose = group;
    groups.push(group);
  }
  const sorted = groups.filter((g) => g !== loose), first = sorted.filter((g) => g.index > 0).sort((a, b) => a.index - b.index), all = [...first, ...sorted.filter((g) => !g.index)];
  if (loose) { const near = isBack ? loose.before : loose.after; all.splice(near ? all.indexOf(near) + isBack : isBack ? 0 : all.length, 0, loose); }
  return all.flatMap((g) => g.list);
};
/** Pasa al siguiente. Al llegar desde otro marco se empieza por el principio, aunque aquí hubiera algo enfocado de antes. */
const tab = (isBack, isArriving) => {
  if (!isArriving && controls.tab(faro.focused(), isBack)) return true;
  const from = isArriving ? null : faro.tabStart(), list = stops([faro.modal() ?? document], from, isBack), i = list.indexOf(from);
  const to = list[i < 0 ? (isBack ? list.length - 1 : 0) : i + (isBack ? -1 : 1)];
  if (!to) { focus(null); return false; }
  focus(to, isBack ? 'back' : true);
  if (isField(to)) select(to, 0, to.value.length);
  faro.reveal(to, 'needed', 'needed');
  return true;
};
faro.hook('tab', tab);
const pick = (e, to) => { const list = [...e.options].filter((o) => !o.disabled), i = Math.min(Math.max(to(list.indexOf(faro.selected(e)), list.length), 0), list.length - 1); if (list[i] && list[i] !== faro.selected(e)) { faro.select(e, list[i]); faro.changed(e); } };
const submitFrom = (e) => {
  const form = faro.form(e);
  if (!form) return;
  if (isField(e) && valueNotes.get(e) !== e.value) fire(e, 'change', Event, { bubbles: true });
  const button = faro.formControls(form).find((b) => (b.type === 'submit' || b.type === 'image') && (b.tagName === 'BUTTON' || b.tagName === 'INPUT'));
  if (button) { if (!button.matches(':disabled')) button.click(); } else if (faro.formControls(form).filter((o) => faro.isTextField(o) && o.tagName === 'INPUT').length <= 1) faro.requestSubmit(form, null);
};
const valueNotes = new WeakMap();
const act = (e, key, m) => {
  // Lo que hace una tecla si nadie lo impide. Devuelve si ha hecho algo.
  if (key === 'Tab' && !(m & (CONTROL | ALT | META))) return tab(!!(m & SHIFT));
  if (key === 'Escape') { const p = faro.popovers().at(-1), d = faro.modal(); if (p) { faro.togglePopover(p, false); return true; } if (d) { d.requestClose(); return true; } return false; }
  if (controls.key(e, key, m)) return true;
  if (isList(e) && !e.matches(':disabled')) { const done = listKey(e, key, m); if (done !== undefined) return done; }
  if (isField(e)) { if (key === 'Enter' && e.tagName === 'INPUT') { submitFrom(e); return true; } return fieldKey(e, key, m); }
  if (isEditable(e) && rich.key(e, key, m)) return true;
  if (m & (META | CONTROL)) { if (key === 'ArrowUp' || key === 'ArrowDown') { scrollFrom(e, 0, key === 'ArrowUp' ? -1e9 : 1e9); return true; } return false; }
  const arrow = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[key];
  if (e.tagName === 'SELECT' && !isList(e)) { if (arrow) { pick(e, (i) => i + arrow); return true; } if (key === ' ' || key === 'Enter') { faro.openSelect(e); return true; } }
  if (e.tagName === 'INPUT' && arrow) {
    if (e.type === 'radio') { const group = faro.radioGroup(e).filter((o) => !o.matches(':disabled')), next = group[(group.indexOf(e) + arrow + group.length) % group.length]; if (next && next !== e) { focus(next, true); next.click(); } return true; }
  }
  const isButton = e.matches('button, summary, input[type=submit], input[type=button], input[type=reset], input[type=image]');
  if (key === 'Enter' && (isButton || e.matches('a[href]'))) { e.click(); return true; }
  if (key === ' ' && (isButton || e.matches('input[type=checkbox], input[type=radio]'))) { faro.setState(e, 'active', true); return true; }
  if (key === 'Enter' && e.tagName === 'INPUT') { submitFrom(e); return true; }
  const [, height] = faro.viewport(), page = height * 0.875;
  const by = { ArrowDown: [0, 40], ArrowUp: [0, -40], ArrowRight: [40, 0], ArrowLeft: [-40, 0], PageDown: [0, page], PageUp: [0, -page], ' ': [0, m & SHIFT ? -page : page] }[key];
  if (by) return scrollFrom(e, ...by);
  if (key === 'Home' || key === 'End') { scrollFrom(e, 0, key === 'Home' ? -1e9 : 1e9); return true; }
  return false;
};
faro.hook('key', (kind, key, code, m, repeat) => {
  if (!document.documentElement) return false;
  if (kind === 'keydown') { faro.gesture(); if (!(m & ~SHIFT)) faro.setHand(false); if (!(m & ~SHIFT) && controls.offerKey(key)) { isSwallowed = true; return true; } }
  // Mientras se compone una letra, las teclas son del método de entrada: la página las ve pasar, pero aquí no hacen nada.
  const isInputMethod = !!composition || key === 'Dead';
  const e = target(), location = code.endsWith('Left') && key.length > 1 && !key.startsWith('Arrow') ? 1 : code.endsWith('Right') && !key.startsWith('Arrow') ? 2 : code.startsWith('Numpad') ? 3 : 0;
  const isFree = fire(e, kind, KeyboardEvent, { bubbles: true, cancelable: true, composed: true, view: faro.view(), key, code, location, repeat, isComposing: !!composition, keyCode: kind === 'keydown' && isInputMethod ? 229 : codeOf(key, code), ...flags(m) });
  if (kind === 'keyup') {
    const now = faro.focused();
    if (key === ' ' && now?.matches(':active')) { faro.setState(now, 'active', false); if (isFree && now === e) now.click(); }
    return !isFree;
  }
  if (isInputMethod) { isSwallowed = false; return true; }
  isSwallowed = !isFree;
  if (!isFree) return true;
  const isDone = (!m && faro.mediaKey(target(), key)) || act(target(), key, m);
  // El espacio y el Intro que ya han servido para algo no se escriben.
  if (isDone && !isField(target()) && !isEditable(target())) isSwallowed = true;
  return isDone;
});
faro.hook('text', (text) => {
  if (!document.documentElement) return false;
  if (composition) return compose(text, true);
  if (isSwallowed) return true;
  const e = target();
  const code = text.codePointAt(0);
  if (!fire(e, 'keypress', KeyboardEvent, { bubbles: true, cancelable: true, composed: true, view: faro.view(), key: text, charCode: code, keyCode: code })) return true;
  if (canWrite(e)) { insert(e, text); return true; }
  if (isEditable(e)) { rich.insert(e, text); return true; }
  if (controls.isDate(e)) { controls.text(e, text); return true; }
  if (isList(e)) { if (!e.matches(':disabled')) listType(e, text); return true; }
  if (e.tagName === 'SELECT') { const found = [...e.options].find((o) => !o.disabled && o.text.toLowerCase().startsWith(text.toLowerCase())); if (found && found !== faro.selected(e)) { faro.select(e, found); faro.changed(e); } return true; }
  return false;
});

// ---------------------------------------------------------------------- portapapeles y órdenes

const copied = () => { const e = faro.focused(); if (isField(e)) { if (e.type === 'password') return ''; const [a, b] = span(e); return e.value.slice(Math.min(a, b), Math.max(a, b)); } return faro.pickedText(true); };
/** A quién se le dice que se copia, se corta o se pega: como en Chromium, a donde empieza lo elegido, salvo en un campo. */
const clipTarget = () => {
  const e = faro.focused(), s = faro.wholeSelection;
  if (isField(e) || !s.rangeCount) return target();
  const start = s.getRangeAt(0).startContainer;
  return start.nodeType === 1 ? start : start.parentElement ?? target();
};
/** Lo que se lleva al copiar. Está vacío de archivos: los de fuera no se pueden pegar todavía. */
const carried = (o) => faro.need(o, 'DataTransfer', 2), typeOf = (t) => { t = String(t).toLowerCase(); return t === 'text' ? 'text/plain' : t; };
const EFFECTS = ['none', 'copy', 'copyLink', 'copyMove', 'link', 'linkMove', 'move', 'all', 'uninitialized'], oneOfThese = (names) => (v) => (names.includes(String(v)) ? String(v) : undefined);
class DataTransfer {
  constructor() { faro.extend(this, 'DataTransfer', ['none', 'none', new Map(), faro.fileList([])]); }
  static { faro.slots(this.prototype, 'DataTransfer', 0, { dropEffect: oneOfThese(['none', 'copy', 'link', 'move']), effectAllowed: oneOfThese(EFFECTS) }); faro.fields(this.prototype, 'DataTransfer', ['files'], 3); }
  get types() { return Object.freeze([...carried(this).keys()]); } get items() { carried(this); return []; }
  clearData(t) { const all = carried(this); if (t === undefined) all.clear(); else all.delete(typeOf(t)); } getData(t) { return carried(this).get(typeOf(t)) ?? ''; } setData(t, v) { carried(this).set(typeOf(t), String(v)); } setDragImage(image, x, y) { carried(this); }
}
faro.expose(DataTransfer);
const clip = (name, text) => { const clipboardData = new DataTransfer(); if (text !== undefined) clipboardData.setData('text/plain', text); const isFree = fire(clipTarget(), name, faro.Events.ClipboardEvent, { bubbles: true, cancelable: true, composed: true, clipboardData }); return [isFree, clipboardData.getData('text/plain')]; };
/** Una orden del menú. Devuelve lo que haya que poner en el portapapeles, o `null`. */
faro.hook('edit', (command, text) => {
  if (!document.documentElement) return null;
  const e = target();
  switch (command) {
    case 'copy': case 'cut': {
      const [isFree, own] = clip(command);
      if (!isFree) return own || null;
      const out = copied();
      if (command === 'cut' && canWrite(e) && out) insert(e, '', 'deleteByCut'); else if (command === 'cut' && isEditable(e) && out) rich.key(e, 'Backspace', 0);
      return out || null;
    }
    case 'paste': if (clip('paste', text)[0]) { if (canWrite(e)) insert(e, text, 'insertFromPaste'); else if (isEditable(e)) rich.insert(e, text); } return null;
    case 'selectAll': if (isList(e)) listAll(e); else if (isField(e)) select(e, 0, e.value.length); else faro.wholeSelection.selectAllChildren(isEditable(e) ? e : document.body); return null;
    case 'undo': case 'redo': if (canWrite(e)) revert(e, command === 'redo'); return null;
    default: return null;
  }
});
/** Han elegido una opción de una lista desplegada. */
faro.hook('choose', (e, index) => { const o = e.options[index]; if (o && !o.disabled && o !== faro.selected(e)) { faro.select(e, o); faro.changed(e); } });
/** Los archivos que han elegido. */
faro.hook('files', (e, list) => { e.files = faro.fileList(list.map(([name, bytes, type, lastModified]) => new File([faro.toArray(bytes)], name, { type, lastModified }))); faro.chosen(e); });
/** El foco llega a un sitio donde se escribe, o se va de él. */
faro.entering = (e) => { if (isField(e)) { valueNotes.set(e, e.value); faro.turnField(e, true); faro.takeChoice(e); faro.showCaret(e, span(e)[1]); } else if (isEditable(e)) rich.enter(e); };
faro.leaving = (e) => { if (isField(e)) faro.turnField(e, false); };

// ---------------------------------------------------------------------- `execCommand`

// Las órdenes que Faro sabe hacer. Las de dar formato no las hace: solo se sabe decir cómo está lo elegido.
/** El campo enfocado, o el texto editable donde está lo elegido. */
const ordered = () => {
  const e = faro.focused();
  if (isField(e)) return { field: e };
  const r = rich.range();
  if (!r) return {};
  let host = r.startContainer.nodeType === 1 ? r.startContainer : r.startContainer.parentElement;
  while (isEditable(host.parentElement)) host = host.parentElement;
  return { host };
};
const canType = ({ field, host }) => (field ? canWrite(field) : !!host);
const hasHistory = ({ field }, side) => !!field && canWrite(field) && !!history.get(field)?.[side].length;
const remove = (on, key) => {
  if (on.host) return void rich.key(on.host, key, 0);
  const [a, b] = span(on.field), to = a !== b ? a : move(on.field, b, key, 0);
  change(on.field, key === 'Delete' ? 'deleteContentForward' : 'deleteContentBackward', '', Math.min(b, to), Math.max(b, to), null);
};
const put = (on, text) => (on.field ? insert(on.field, text) : rich.insert(on.host, text));
/** Copiar y cortar desde un guion, como en Chromium: solo justo después de que la persona haga algo. */
const toClipboard = (name, on) => {
  if (!faro.isActivated()) return;
  const [isFree, own] = clip(name);
  const out = isFree ? copied() : own;
  if (out) faro.copy(out);
  if (isFree && name === 'cut' && out && canType(on)) remove(on, 'Delete');
};
/** Cada orden: si ahora se puede, y lo que hace. */
const COMMANDS = {
  selectall: [() => true, ({ field, host }) => { if (field) select(field, 0, field.value.length); else faro.wholeSelection.selectAllChildren(host ?? document.body ?? document.documentElement); }],
  unselect: [({ field }) => !!field || faro.wholeSelection.rangeCount > 0, ({ field }) => { if (field) place(field, span(field)[1]); else faro.wholeSelection.removeAllRanges(); }],
  inserttext: [canType, put],
  // En un campo de una línea contesta que sí y no hace nada.
  insertlinebreak: [canType, (on) => { if (!on.field) rich.key(on.host, 'Enter', 0); else if (on.field.tagName === 'TEXTAREA') insert(on.field, '\n', 'insertLineBreak'); }],
  delete: [canType, (on) => remove(on, 'Backspace')],
  forwarddelete: [canType, (on) => remove(on, 'Delete')],
  undo: [(on) => hasHistory(on, 'undo'), ({ field }) => revert(field, false)],
  redo: [(on) => hasHistory(on, 'redo'), ({ field }) => revert(field, true)],
  copy: [() => faro.isActivated(), (on) => toClipboard('copy', on)],
  cut: [() => faro.isActivated(), (on) => toClipboard('cut', on)],
};
const commandOf = (name) => COMMANDS[String(name).toLowerCase()];

/** Los padres de los textos elegidos; con el cursor solo, el del suyo. */
const chosenTexts = () => {
  const s = faro.wholeSelection;
  if (!s.rangeCount || isField(faro.focused())) return [];
  const r = s.getRangeAt(0), out = [];
  if (!r.collapsed) for (const [node, from, to] of faro.textsIn(r)) if (node.data.slice(from, to).trim()) out.push(node.parentElement);
  if (out.length) return out;
  const node = r.startContainer, e = node.nodeType === 1 ? node : node.parentElement;
  return e ? [e] : [];
};
const decorated = (e, line) => { for (; e; e = e.parentElement) if (getComputedStyle(e).textDecorationLine.includes(line)) return true; return false; };
const aligned = (e, how) => { const s = getComputedStyle(e), own = s.textAlign, isRtl = s.direction === 'rtl'; return (own === 'start' ? (isRtl ? 'right' : 'left') : own === 'end' ? (isRtl ? 'left' : 'right') : own) === how; };
const listed = (e, tag) => e.closest('li')?.parentElement?.tagName === tag;
/** Cómo está lo elegido respecto a cada orden de formato. */
const STATES = {
  bold: (e) => +getComputedStyle(e).fontWeight >= 600, italic: (e) => getComputedStyle(e).fontStyle !== 'normal',
  underline: (e) => decorated(e, 'underline'), strikethrough: (e) => decorated(e, 'line-through'),
  subscript: (e) => !!e.closest('sub') || getComputedStyle(e).verticalAlign === 'sub', superscript: (e) => !!e.closest('sup') || getComputedStyle(e).verticalAlign === 'super',
  justifyleft: (e) => aligned(e, 'left'), justifycenter: (e) => aligned(e, 'center'), justifyright: (e) => aligned(e, 'right'), justifyfull: (e) => aligned(e, 'justify'),
  insertunorderedlist: (e) => listed(e, 'UL'), insertorderedlist: (e) => listed(e, 'OL'),
};
const stateOf = (name) => { const is = STATES[String(name).toLowerCase()]; if (!is) return false; const all = chosenTexts(); return all.length > 0 && all.every(is); };
const needName = (method, count) => { if (!count) throw new TypeError(`Failed to execute '${method}' on 'Document': 1 argument required, but only 0 present.`); };

faro.mixin(Document.prototype, {
  execCommand(name, ui, value = '') {
    needName('execCommand', arguments.length);
    const command = commandOf(name), on = ordered();
    if (!command || !command[0](on)) return false;
    const before = isOrdered;
    isOrdered = true;
    try { command[1](on, String(value)); } finally { isOrdered = before; }
    return true;
  },
  queryCommandSupported(name) { needName('queryCommandSupported', arguments.length); return !!commandOf(name); },
  queryCommandEnabled(name) { needName('queryCommandEnabled', arguments.length); const command = commandOf(name); return !!command && !!command[0](ordered()); },
  queryCommandState(name) { needName('queryCommandState', arguments.length); return stateOf(name); },
  queryCommandIndeterm(name) { needName('queryCommandIndeterm', arguments.length); return false; },
  // Como en Chromium: en las órdenes de formato, el estado escrito, y en las de alinear, cómo está alineado.
  queryCommandValue(name) {
    needName('queryCommandValue', arguments.length);
    const own = String(name).toLowerCase();
    if (!(own in STATES)) return '';
    if (!own.startsWith('justify')) return String(stateOf(own));
    const all = chosenTexts();
    return ['left', 'center', 'right', 'justify'].find((how) => all.length && all.every((e) => aligned(e, how))) ?? 'left';
  },
});

// ---------------------------------------------------------------------- buscar en la página

const plain = (text) => { let out = ''; const at = []; for (let i = 0; i < text.length; i++) { const c = text[i].normalize?.('NFD')[0] ?? text[i], low = c.toLowerCase(); for (const l of low) { out += l; at.push(i); } } at.push(text.length); return [out, at]; };
/** Dónde está `wanted` en la página: [nodo, desde, nodo, hasta], en orden. `as` dice qué letras se comparan y de dónde sale cada una. */
const occurrences = (wanted, as) => {
  // El texto seguido de cada bloque, y de qué nodo sale cada letra.
  const found = [], walk = document.createTreeWalker(document.body ?? document, NodeFilter.SHOW_TEXT);
  let block = null, run = [], text = '';
  const flush = () => {
    const [shown, at] = as(text);
    for (let i = shown.indexOf(wanted); i >= 0 && found.length < 9999; i = shown.indexOf(wanted, i + wanted.length)) {
      const spot = (o, isEnd) => { for (const [n, from] of run) if (o < from + n.length || (isEnd && o === from + n.length)) return [n, o - from]; return null; };
      const a = spot(at[i], false), b = spot(at[i + wanted.length - 1] + 1, true);
      if (a && b) found.push([...a, ...b]);
    }
    run = []; text = '';
  };
  for (let n = walk.nextNode(); n; n = walk.nextNode()) {
    const e = n.parentElement;
    if (!n.data.trim() || ['SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE'].includes(e.tagName) || !faro.isRendered(e) || getComputedStyle(e).visibility !== 'visible') continue;
    let b = e; while (b && getComputedStyle(b).display.startsWith('inline')) b = b.parentElement;
    if (b !== block) { flush(); block = b; }
    run.push([n, text.length]); text += n.data;
  }
  flush();
  return found;
};
/** Elige una de las encontradas y la pone a la vista. */
const showFound = ([a, from, b, to]) => {
  faro.wholeSelection.setBaseAndExtent(a, from, b, to);
  const r = document.createRange(); r.setStart(a, from); r.setEnd(b, to);
  const [, height] = faro.viewport();
  a.parentElement.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  const now = r.getBoundingClientRect();
  if (now.top < 0 || now.bottom > height) G.scrollBy(0, now.top - height / 2);
};
/** Como las compara `window.find`: sin mayúsculas ni minúsculas, si no se piden. */
const cased = (isExact) => (text) => {
  let out = ''; const at = [];
  for (let i = 0; i < text.length; i++) for (const c of isExact ? text[i] : text[i].toLowerCase()) { out += c; at.push(i); }
  at.push(text.length);
  return [out, at];
};
faro.mixin(G, {
  /** Busca desde lo elegido y elige lo que encuentra. */
  find(query = '', isExact = false, isBack = false, wraps = false) {
    const wanted = cased(isExact)(arguments.length ? String(query) : '')[0];
    if (!wanted) return false;
    const found = occurrences(wanted, cased(isExact)), s = faro.wholeSelection;
    let next = isBack ? found[found.length - 1] : found[0];
    if (s.rangeCount) {
      const edge = s.getRangeAt(0), r = document.createRange();
      next = null;
      for (const one of found) {
        r.setStart(one[0], one[1]); r.setEnd(one[2], one[3]);
        // Hacia delante, la primera que empieza donde acaba lo elegido o después; hacia atrás, la última que acaba donde empieza o antes.
        if (isBack) { if (r.compareBoundaryPoints(Range.START_TO_END, edge) <= 0) next = one; } else if (r.compareBoundaryPoints(Range.END_TO_START, edge) >= 0) { next = one; break; }
      }
      if (!next && wraps) next = isBack ? found[found.length - 1] : found[0];
    }
    if (!next) return false;
    showFound(next);
    return true;
  },
});

let lastFound = null;
faro.hook('find', (query, isBack) => {
  const s = faro.wholeSelection;
  if (!query) { lastFound = null; return 0; }
  const [wanted] = plain(query), found = occurrences(wanted, plain);
  if (!found.length) { s.removeAllRanges(); lastFound = null; return 0; }
  // Se sigue desde lo último encontrado o, al empezar, desde lo que se ve.
  let i = lastFound ? found.findIndex(([n, o]) => n === lastFound[0].deref() && o === lastFound[1]) : -1;
  if (i >= 0) { if (lastFound[2] === query) i = (i + (isBack ? -1 : 1) + found.length) % found.length; } else { i = found.findIndex(([n]) => faro.rect(n.parentElement)[1] >= 0); if (i < 0) i = 0; }
  const [a, from] = found[i];
  lastFound = [new WeakRef(a), from, query];
  showFound(found[i]);
  return (i + 1) * 1e6 + found.length;
});
