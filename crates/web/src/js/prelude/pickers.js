// Los campos que no son solo texto: fechas por partes, deslizadores, colores y sugerencias. Lo que hacen con el ratón, con el teclado y al elegir en lo
// que abren. `input.js` pregunta aquí antes de hacer lo de siempre.
const G = globalThis, { fire } = faro, Today = G.Date;

const DATES = ['date', 'time', 'datetime-local', 'month', 'week'];
const isInput = (e) => e?.tagName === 'INPUT';
const isDate = (e) => isInput(e) && DATES.includes(e.type);
const canChange = (e) => !e.readOnly && !e.matches(':disabled');
const year = () => new Today().getFullYear();

/** Hace algo que puede cambiar un valor y, si lo cambia, lo cuenta. */
const telling = (e, work) => { const old = e.value, out = work(); if (e.value !== old) faro.changed(e); return out; };

/** Abre lo que tenga un campo para elegir. */
const open = (e) => {
  if (!isInput(e)) faro.openSelect(e);
  else if (e.type === 'file') faro.openFiles(e);
  else if (isDate(e) || e.type === 'color') { if (canChange(e)) faro.openPicker(e); } else if (faro.isTextField(e)) suggest(e, true);
};
faro.showPicker = (e) => {
  const no = (name, why) => faro.fail(name, `Failed to execute 'showPicker' on '${e.constructor.name}': ${why}`);
  if (isInput(e) ? !canChange(e) : e.matches(':disabled')) no('InvalidStateError', `${e.constructor.name}::showPicker() cannot be used on immutable controls.`);
  if (!faro.isActivated()) no('NotAllowedError', `${isInput(e) ? 'HTMLInputElement::' : ''}showPicker() requires user activation.`);
  open(e);
};

// ---------------------------------------------------------------------- lo que ha hecho la persona hace poco

/** Lo que dura el permiso que da un clic o una tecla, en milisegundos. */
const GESTURE = 5000;
let gesture = -Infinity;
const { performance } = G, { now } = performance;
faro.gesture = () => { gesture = now.call(performance); };
faro.isActivated = () => now.call(performance) - gesture < GESTURE;

// ---------------------------------------------------------------------- sugerencias de un <datalist>

let offer = null;
const hide = () => { if (offer) { const { e } = offer; offer = null; faro.suggest(e); } };
/** Enseña lo que propone un campo: todo, o solo lo que contiene lo escrito. */
const suggest = (e, isAll = false) => {
  if (!e.hasAttribute('list') || !canChange(e)) return hide();
  const text = isAll ? '' : e.value, values = faro.suggestions(e, text);
  if (!values.length) return hide();
  offer = { e, text, values, at: -1 };
  faro.suggest(e, text, -1);
};
/** Pone la sugerencia elegida. */
const accept = (e, value) => {
  hide();
  if (!canChange(e)) return;
  faro.setValue(e, value);
  fire(e, 'input', InputEvent, { bubbles: true, composed: true, inputType: 'insertReplacementText', data: value });
  if (e.isConnected) fire(e, 'change', Event, { bubbles: true });
  faro.noteValue(e);
};
/** Las teclas que son de la lista abierta: la página ni se entera de ellas. */
const offerKey = (key) => {
  if (!offer) return false;
  const { e, values, text } = offer, n = values.length;
  if (faro.focused() !== e) { hide(); return false; }
  switch (key) {
    // Pasado el último se vuelve a no tener ninguna marcada.
    case 'ArrowDown': offer.at = offer.at + 1 >= n ? -1 : offer.at + 1; faro.suggest(e, text, offer.at); return true;
    case 'ArrowUp': offer.at = offer.at < 0 ? n - 1 : offer.at - 1; faro.suggest(e, text, offer.at); return true;
    case 'Enter': if (offer.at < 0) { hide(); return false; } accept(e, values[offer.at]); return true;
    case 'Tab': if (offer.at >= 0) accept(e, values[offer.at]); else hide(); return false;
    case 'Escape': hide(); return true;
    default: return false;
  }
};

// ---------------------------------------------------------------------- fechas por partes

const dateKey = (e, key, m) => {
  // El calendario se abre desde cualquier parte.
  const isOnButton = faro.isOnDateButton(e);
  if (key === ' ' || key === 'F4' || (m & 4 && key === 'ArrowDown') || (isOnButton && key === 'Enter')) { open(e); return true; }
  if (m & ~1) return false;
  if (!canChange(e) && !['ArrowLeft', 'ArrowRight'].includes(key)) return key === 'ArrowUp' || key === 'ArrowDown';
  return telling(e, () => faro.dateKey(e, key, year())) > 0;
};

// ---------------------------------------------------------------------- deslizadores

/** Pone un deslizador donde está el ratón. Devuelve si ha cambiado. */
const slide = (e, x, y) => {
  const [min, max, , isVertical, isFlipped] = faro.sliderInfo(e), [left, top, width, height] = faro.rect(e), old = e.value;
  const length = isVertical ? height : width, at = (isVertical ? y - top : x - left) - 8;
  const part = Math.min(Math.max(at / Math.max(length - 16, 1), 0), 1);
  faro.setValue(e, faro.fromNumber(e, min + (isFlipped ? 1 - part : part) * (max - min)));
  if (e.value === old) return false;
  fire(e, 'input', Event, { bubbles: true, composed: true });
  return true;
};
const rangeKey = (e, key) => {
  if (!canSlide(e)) return false;
  const [min, max, step, isVertical, isFlipped] = faro.sliderInfo(e), now = faro.asNumber(e);
  // Sin pasos, cada tecla mueve una centésima parte del camino, y las de página, una décima.
  const small = step || (max - min) / 100, large = Math.max((max - min) / 10, small), isRtl = isFlipped && !isVertical, up = isVertical && !isFlipped ? -small : small;
  const to = {
    ArrowUp: now + up, ArrowDown: now - up, ArrowRight: now + (isRtl ? -small : small), ArrowLeft: now - (isRtl ? -small : small),
    PageUp: now + large, PageDown: now - large, Home: min, End: max,
  }[key];
  if (to === undefined) return false;
  telling(e, () => faro.setValue(e, faro.fromNumber(e, to)));
  return true;
};
const canSlide = (e) => !e.matches(':disabled');

// ---------------------------------------------------------------------- lo que usa input.js

faro.controls = {
  isDate, offerKey, suggest, slide, hide,
  /** Un campo ha recibido o perdido el teclado. */
  focused(e, old, how) { if (isDate(old)) faro.dateLeave(old); if (offer && offer.e !== e) hide(); if (isDate(e)) faro.dateFocus(e, how); },
  /** Pasa a la parte siguiente de una fecha. Falso si hay que ir a otro campo. */
  tab: (e, isBack) => isDate(e) && faro.dateStep(e, isBack),
  /** Han pulsado con el ratón. Devuelve lo que se arrastra, si se arrastra algo, o si ya está hecho todo. */
  down(e, x, y) {
    if (!isInput(e) || e.matches(':disabled')) return false;
    if (isDate(e)) { if (faro.dateFocus(e, [x, y])) open(e); return true; }
    if (e.type === 'range') return { kind: 'range', e, changed: slide(e, x, y) };
    return false;
  },
  /** Una tecla. Devuelve si ha servido para algo. */
  key(e, key, m) {
    if (!isInput(e)) return false;
    if (isDate(e)) return dateKey(e, key, m);
    if (e.type === 'range') return !(m & ~1) && rangeKey(e, key);
    if (e.type === 'color' && (key === ' ' || key === 'Enter')) { open(e); return true; }
    if (faro.isTextField(e) && e.hasAttribute('list') && (key === 'ArrowDown' || key === 'ArrowUp') && e.type !== 'number' && !(m & ~1)) { suggest(e); return !!offer; }
    return false;
  },
  /** Una letra en un campo de fecha. */
  text(e, text) { if (canChange(e)) for (const c of [...text].slice(0, 40)) telling(e, () => faro.dateWrite(e, c, year(), now.call(performance))); },
};
/** Lo que había en un campo al abrir lo que tenga para elegir. */
const before = new WeakMap();
/** Han elegido algo en lo que se ha abierto: una fecha, un color o una sugerencia. Mientras se busca se cuenta cada valor, y al terminar, que ha cambiado. */
faro.hook('pick', (e, value, isDone) => {
  if (!isInput(e) || !e.isConnected || !canChange(e)) return;
  if (faro.isTextField(e)) { accept(e, value); return; }
  if (!isDate(e) && e.type !== 'color') return;
  if (!before.has(e)) before.set(e, e.value);
  const old = e.value;
  // Las fechas llegan como números, y las sugerencias, como texto.
  faro.setValue(e, isDate(e) && value !== '' && Number.isFinite(Number(value)) ? faro.fromNumber(e, Number(value)) : value);
  if (e.value !== old) fire(e, 'input', Event, { bubbles: true, composed: true });
  if (isDone) { const first = before.get(e); before.delete(e); if (e.value !== first && e.isConnected) fire(e, 'change', Event, { bubbles: true }); }
});
faro.hook('activated', faro.gesture);

// ---------------------------------------------------------------------- el valor, de otras maneras

const NUMERIC = [...DATES, 'number', 'range'], AS_DATE = ['date', 'month', 'time', 'week'];
const wrong = (name, why) => faro.fail('InvalidStateError', `Failed to ${name} on 'HTMLInputElement': ${why}`);
faro.valueAs = {
  number: (e) => (NUMERIC.includes(e.type) ? faro.asNumber(e) + 0 : NaN),
  setNumber(e, v) {
    v = Number(v);
    if (v === Infinity || v === -Infinity) throw new TypeError("Failed to set the 'valueAsNumber' property on 'HTMLInputElement': The value provided is infinite.");
    if (!NUMERIC.includes(e.type)) wrong("set the 'valueAsNumber' property", 'This input element does not support Number values.');
    faro.setValue(e, Number.isNaN(v) ? '' : faro.fromNumber(e, v));
  },
  date(e) {
    const n = AS_DATE.includes(e.type) ? faro.asNumber(e) : NaN;
    return Number.isNaN(n) ? null : new Today(e.type === 'month' ? Today.UTC(1970, n) : n);
  },
  setDate(e, d) {
    if (!AS_DATE.includes(e.type)) wrong("set the 'valueAsDate' property", 'This input element does not support Date values.');
    if (d === null || d === undefined) { faro.setValue(e, ''); return; }
    if (!(d instanceof Today)) throw new TypeError("Failed to set the 'valueAsDate' property on 'HTMLInputElement': Failed to convert value to 'object'.");
    const n = d.getTime();
    faro.setValue(e, faro.fromNumber(e, e.type === 'month' ? (d.getUTCFullYear() - 1970) * 12 + d.getUTCMonth() : n));
  },
  step(e, name, n) {
    if (!NUMERIC.includes(e.type)) wrong(`execute '${name}'`, 'This form element is not steppable.');
    if (e.step.toLowerCase() === 'any') wrong(`execute '${name}'`, 'This form element does not have an allowed value step.');
    n = Math.trunc(Number(n)) || 0;
    const to = faro.walk(e, (name === 'stepDown' ? -1 : 1) * n);
    if (to !== null) faro.setValue(e, to);
  },
};
