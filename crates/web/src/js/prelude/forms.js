// Los formularios: sus campos, la validación, el envío y lo que pasa al pulsar.
const G = globalThis, { text, flag, int, link, choice } = faro.reflect, { html } = faro;

// ---------------------------------------------------------------------- validación

const FLAGS = ['valueMissing', 'typeMismatch', 'patternMismatch', 'tooLong', 'tooShort', 'rangeUnderflow', 'rangeOverflow', 'stepMismatch', 'badInput', 'customError'];
const custom = new WeakMap(), validities = new WeakMap();
/** Los tipos que hacen caso de `pattern`. */
const PATTERNED = ['text', 'search', 'url', 'tel', 'email', 'password'];
const fitsPattern = (e) => {
  const pattern = e.tagName === 'INPUT' && PATTERNED.includes(e.type) && e.getAttribute('pattern'), value = pattern ? e.value : '';
  if (!pattern || !value) return true;
  try { return new RegExp(`^(?:${pattern})$`, 'v').test(value); } catch { /* un patrón mal escrito no cuenta */ return true; }
};
/** Todo lo que no vale de un campo: puede ser más de una cosa a la vez. */
const problems = (e) => [...(custom.get(e) ? ['customError'] : []), ...faro.problems(e), ...(fitsPattern(e) ? [] : ['patternMismatch'])];
const problem = (e) => problems(e)[0] ?? null;
class ValidityState {
  #e;
  constructor(e) { this.#e = e; }
  static { for (const f of FLAGS) Object.defineProperty(this.prototype, f, { get() { return problems(this.#e).includes(f); }, configurable: true, enumerable: true }); }
  get valid() { return !problem(this.#e); }
  static { Object.defineProperty(this.prototype, 'valid', { enumerable: true }); }
}
faro.expose(ValidityState);
const MESSAGES = {
  valueMissing: (e) => ({ checkbox: 'Marca esta casilla de verificación si quieres continuar.', radio: 'Selecciona una de estas opciones.', file: 'Selecciona un archivo.' })[e.type] ?? (e.tagName === 'SELECT' ? 'Selecciona un elemento de la lista.' : 'Completa este campo'),
  typeMismatch: (e) => (e.type === 'email' ? (e.value.includes('@') ? 'Introduce una dirección de correo electrónico válida.' : `Incluye un signo "@" en la dirección de correo electrónico. La dirección "${e.value}" no incluye el signo "@".`) : 'Introduce una URL'),
  patternMismatch: (e) => 'Utiliza un formato que coincida con el solicitado' + (e.title ? '\n' + e.title : ''),
  tooShort: (e) => `Aumenta la longitud del texto a ${e.minLength} caracteres como mínimo (actualmente, el texto tiene ${e.value.length} caracteres).`,
  rangeUnderflow: (e) => `El valor debe ser superior o igual a ${e.min}`, rangeOverflow: (e) => `El valor debe ser inferior o igual a ${e.max}`,
  badInput: (e) => (e.type === 'number' ? 'Introduce un número.' : 'Introduce un valor válido. El campo está incompleto o contiene una fecha no válida.'),
  stepMismatch: () => 'Introduce un valor válido.', customError: (e) => custom.get(e),
};
const canValidate = (e) => !e.matches(':disabled') && !e.closest('datalist') && !['hidden', 'button', 'reset'].includes(e.type) && !e.readOnly && !['OUTPUT', 'FIELDSET', 'OBJECT'].includes(e.tagName);
const validates = {
  get validity() { return new ValidityState(this); }, get willValidate() { return canValidate(this); },
  get validationMessage() { const p = canValidate(this) && problem(this); return p ? MESSAGES[p]?.(this) ?? '' : ''; },
  setCustomValidity(m) { custom.set(this, String(m)); faro.setState(this, 'invalid', !!m); },
  checkValidity() { return !canValidate(this) || !problem(this) || (faro.fire(this, 'invalid', Event, { cancelable: true }), false); },
  reportValidity() {
    if (!canValidate(this) || !problem(this)) return true;
    if (faro.fire(this, 'invalid', Event, { cancelable: true })) this.focus();
    return false;
  },
  get form() { return faro.form(this); },
  get labels() { return labelsOf(this); },
};

// Un `<object>` no se valida, pero contesta a todo lo de validar.
faro.mixin(HTMLObjectElement.prototype, {
  get validity() { return validities.get(this) ?? validities.set(this, new ValidityState(this)).get(this); },
  get willValidate() { return false; }, get validationMessage() { return ''; }, get form() { return faro.form(this); },
  setCustomValidity(m) { custom.set(this, String(m)); }, checkValidity() { return true; }, reportValidity() { return true; },
});

// ---------------------------------------------------------------------- campos

const TEXT = ['text', 'search', 'tel', 'url', 'email', 'password', 'number', 'date', 'month', 'week', 'time', 'datetime-local', 'range', 'color'];
const TYPES = [...TEXT, 'hidden', 'checkbox', 'radio', 'file', 'submit', 'image', 'reset', 'button'];
// Lo elegido en un campo: [donde empezó, donde está el cursor, hacia dónde se dice que va]. Con el ratón, en un Mac, no va hacia ningún lado.
const CHOOSES = ['text', 'search', 'tel', 'url', 'password'], WAYS = ['none', 'forward', 'backward'], MAX = 0xffffffff, ends = new WeakMap(), telling = new WeakSet();
faro.span = (e) => { const [from, to] = faro.selection(e), own = ends.get(e); return own && Math.min(own[0], own[1]) === from && Math.max(own[0], own[1]) === to ? own : [from, to, 'none']; };
/** Avisa, al acabar lo que se está haciendo, de que ha cambiado lo elegido en un campo. Si es de un componente, lo dice el documento. */
const tellChoice = (e) => { if (faro.isShadow(e.getRootNode())) faro.tellSelection(); else if (!telling.has(e)) { telling.add(e); faro.queueTask(() => { telling.delete(e); faro.fire(e, 'selectionchange', Event, { bubbles: true }); }); } };
/** Si es el que tiene el foco, lo elegido de la página pasa a ser lo suyo. */
faro.takeChoice = (e) => { const isNew = faro.focused() === e && faro.enterField(e); if (isNew) tellChoice(e); return isNew; };
/** Elige en un campo desde un sitio hasta otro, que es donde queda el cursor. Devuelve si no era lo que ya había en él. */
faro.choose = (e, anchor, caret, way = 'none') => {
  const was = faro.span(e), from = Math.min(anchor, caret), to = Math.max(anchor, caret), isSame = Math.min(was[0], was[1]) === from && Math.max(was[0], was[1]) === to && was[2] === way;
  ends.set(e, [anchor, caret, way]); faro.setSelection(e, from, to);
  faro.takeChoice(e);
  if (!isSame) tellChoice(e);
  return !isSame;
};
/** Pone otro valor. El cursor se va al final, salvo que sea el mismo. */
const putValue = (e, v) => { const was = faro.selection(e); faro.setValue(e, v); const now = faro.selection(e); if (was[0] !== now[0] || was[1] !== now[1]) { faro.takeChoice(e); tellChoice(e); } };
const kindOf = (e) => (e.localName === 'textarea' ? 'HTMLTextAreaElement' : 'HTMLInputElement');
const isChooser = (e) => e.localName === 'textarea' || CHOOSES.includes(e.type);
const needsChooser = (e, what) => { if (!isChooser(e)) faro.fail('InvalidStateError', `Failed to ${what} '${kindOf(e)}': The input element's type ('${e.type}') does not support selection.`); };
const needsArgs = (e, args, count, name) => { if (args.length < count) throw new TypeError(`Failed to execute '${name}' on '${kindOf(e)}': ${count} argument${count > 1 ? 's' : ''} required, but only ${args.length} present.`); };
/** Lo que pide la página: entre los límites del texto y sin darle la vuelta. */
const chooseIn = (e, from, to, way) => {
  to = Math.min(to >>> 0, textLength(e)); from = Math.min(from >>> 0, to); way = WAYS.includes(way) ? way : 'none';
  if (way === 'backward' ? faro.choose(e, to, from, way) : faro.choose(e, from, to, way)) faro.queueTask(() => faro.fire(e, 'select', Event, { bubbles: true }));
};
const textLength = (e) => (e.type === 'number' ? faro.typed(e) : faro.value(e)).length;
const selecting = {
  get selectionStart() { return isChooser(this) ? faro.selection(this)[0] : null; },
  set selectionStart(v) { needsChooser(this, "set the 'selectionStart' property on"); v >>>= 0; const [, to] = faro.selection(this); chooseIn(this, v, Math.max(v, to), faro.span(this)[2]); },
  get selectionEnd() { return isChooser(this) ? faro.selection(this)[1] : null; },
  set selectionEnd(v) { needsChooser(this, "set the 'selectionEnd' property on"); v >>>= 0; const [from] = faro.selection(this); chooseIn(this, Math.min(from, v), v, faro.span(this)[2]); },
  get selectionDirection() { return isChooser(this) ? faro.span(this)[2] : null; },
  set selectionDirection(v) { needsChooser(this, "set the 'selectionDirection' property on"); chooseIn(this, ...faro.selection(this), String(v)); },
  setSelectionRange(from, to, way) { needsArgs(this, arguments, 2, 'setSelectionRange'); needsChooser(this, "execute 'setSelectionRange' on"); chooseIn(this, from, to, String(way)); },
  select() { if (faro.isTextField(this)) chooseIn(this, 0, MAX); if (faro.isFocusable(this)) this.focus(); },
  setRangeText(s, from, to, how = 'preserve') {
    needsArgs(this, arguments, 1, 'setRangeText');
    const what = `execute 'setRangeText' on '${kindOf(this)}'`;
    if (arguments.length === 2) throw new TypeError(`Failed to ${what}: Overload resolution failed.`);
    s = String(s); how = faro.oneOf(how, ['select', 'start', 'end', 'preserve'], 'SelectionMode', `Failed to ${what}: `);
    needsChooser(this, "execute 'setRangeText' on");
    const v = this.value, was = faro.selection(this);
    let [a, b] = was;
    if (arguments.length === 1) [from, to] = was; else { from >>>= 0; to >>>= 0; }
    if (from > to) faro.fail('IndexSizeError', `Failed to ${what}: The provided start value (${from}) is larger than the provided end value (${to}).`);
    from = Math.min(from, v.length); to = Math.min(to, v.length);
    const end = from + s.length, more = end - to;
    faro.setValue(this, v.slice(0, from) + s + v.slice(to)); faro.setSelection(this, ...was);
    if (how === 'preserve') { a = a > to ? a + more : Math.min(a, from); b = b > to ? b + more : b > from ? end : b; } else [a, b] = [how === 'end' ? end : from, how === 'start' ? from : end];
    chooseIn(this, a, b);
  },
};
const common = { name: text('name'), disabled: flag('disabled') };
const field = { ...common, required: flag('required'), autocomplete: text('autocomplete') };
const submits = {
  formAction: { get() { return this.hasAttribute('formaction') ? faro.url(this.getAttribute('formaction'), faro.baseUrl())?.[0] ?? '' : location.href; }, set(v) { this.setAttribute('formaction', v); } },
  formMethod: choice('formmethod', ['get', 'post', 'dialog']), formEnctype: text('formenctype'), formTarget: text('formtarget'), formNoValidate: flag('formnovalidate'),
};
const files = new WeakMap();
faro.fileList = faro.listing('FileList');
html('HTMLInputElement', {
  ...field, ...submits, type: choice('type', TYPES, 'text'), defaultValue: text('value'), defaultChecked: flag('checked'), placeholder: text('placeholder'), min: text('min'), max: text('max'), step: text('step'),
  pattern: text('pattern'), readOnly: flag('readonly'), multiple: flag('multiple'), accept: text('accept'), alt: text('alt'), src: link('src'), size: int('size', 20, 1), minLength: int('minlength', -1, 0), maxLength: int('maxlength', -1, 0), dirName: text('dirname'),
}, HTMLElement, validates, selecting, {
  
  get value() { return this.type === 'file' ? (this.files[0] ? 'C:\\fakepath\\' + this.files[0].name : '') : faro.value(this); },
  set value(v) {
    v = v === null ? '' : String(v);
    if (this.type === 'file') { if (v) faro.fail('InvalidStateError', "Failed to set the 'value' property on 'HTMLInputElement': This input element accepts a filename, which may only be programmatically set to the empty string."); files.delete(this); return; }
    TEXT.includes(this.type) ? putValue(this, v) : this.setAttribute('value', v);
  },
  get checked() { return faro.checked(this); }, set checked(v) { faro.setChecked(this, !!v); },
  get indeterminate() { return faro.indeterminate(this); }, set indeterminate(v) { faro.setIndeterminate(this, !!v); },
  get valueAsNumber() { return faro.valueAs.number(this); }, set valueAsNumber(v) { faro.valueAs.setNumber(this, v); },
  get valueAsDate() { return faro.valueAs.date(this); }, set valueAsDate(d) { faro.valueAs.setDate(this, d); },
  get list() { const id = this.getAttribute('list'), e = id ? this.getRootNode().getElementById?.(id) : null; return e?.tagName === 'DATALIST' ? e : null; },
  get files() { if (this.type !== 'file') return null; if (!files.has(this)) files.set(this, faro.fileList([])); return files.get(this); },
  set files(v) { if (v !== null && v !== undefined && !faro.isListing(v, 'FileList')) throw new TypeError("Failed to set the 'files' property on 'HTMLInputElement': Failed to convert value to 'FileList'."); if (v && this.type === 'file') files.set(this, v); },
  stepUp(n = 1) { faro.valueAs.step(this, 'stepUp', n); }, stepDown(n = 1) { faro.valueAs.step(this, 'stepDown', n); }, showPicker() { faro.showPicker(this); },
});
html('HTMLTextAreaElement', { ...field, placeholder: text('placeholder'), readOnly: flag('readonly'), rows: int('rows', 2, 1), cols: int('cols', 20, 1), minLength: int('minlength', -1, 0), maxLength: int('maxlength', -1, 0), wrap: text('wrap'), dirName: text('dirname') }, HTMLElement, validates, selecting, {
   get type() { return 'textarea'; }, get textLength() { return this.value.length; },
  get value() { return faro.value(this); }, set value(v) { putValue(this, v === null ? '' : String(v)); },
  get defaultValue() { return this.textContent; }, set defaultValue(v) { this.textContent = v; },
});
/** Los que se eligen con JavaScript, que pueden no tener nombre. */
const popovers = new WeakMap(), commanded = new WeakMap();
const COMMANDS = ['toggle-popover', 'show-popover', 'hide-popover', 'show-modal', 'close', 'request-close'];
/** El elemento que nombra un atributo de un botón, o el que se le ha puesto con JavaScript. */
const pointed = (button, set, name) => { const own = set.get(button)?.deref(), id = button.getAttribute(name); return id ? button.getRootNode().getElementById(id) : id === '' && own?.isConnected ? own : null; };
const point = (button, set, name, property, e) => {
  if (e != null && !faro.isElement(e)) throw new TypeError(`Failed to set the '${property}' property on 'HTMLButtonElement': Failed to convert value to 'Element'.`);
  if (e == null) { set.delete(button); button.removeAttribute(name); } else { button.setAttribute(name, ''); set.set(button, new WeakRef(e)); }
};
html('HTMLButtonElement', {
  ...common, ...submits, type: choice('type', ['submit', 'reset', 'button'], 'submit'), value: text('value'), popoverTargetAction: choice('popovertargetaction', ['toggle', 'show', 'hide'], 'toggle'),
}, HTMLElement, validates, {
  get popoverTargetElement() { return pointed(this, popovers, 'popovertarget'); }, set popoverTargetElement(e) { point(this, popovers, 'popovertarget', 'popoverTargetElement', e); },
  get commandForElement() { return pointed(this, commanded, 'commandfor'); }, set commandForElement(e) { point(this, commanded, 'commandfor', 'commandForElement', e); },
  get command() { const v = this.getAttribute('command') ?? '', known = v.toLowerCase(); return v.startsWith('--') ? v : COMMANDS.includes(known) ? known : ''; }, set command(v) { this.setAttribute('command', v); },
});
html('HTMLOptionElement', { disabled: flag('disabled'), defaultSelected: flag('selected'), label: { get() { return this.getAttribute('label') ?? this.text; }, set(v) { this.setAttribute('label', v); } } }, HTMLElement, {
  get value() { return faro.value(this); }, set value(v) { this.setAttribute('value', v); },
  get text() { return this.textContent.split("\n").join(" ").split("\t").join(" ").split(" ").filter(Boolean).join(' '); }, set text(v) { this.textContent = v; },
  get selected() { return faro.checked(this); },
  // La que un guion elige en una lista se desplaza hasta verse.
  set selected(v) { const was = faro.checked(this); faro.setChecked(this, !!v); const s = v && !was && this.closest('select'); if (s) faro.picked(s, this, s.multiple); },
  get index() { return [...(this.closest('select')?.options ?? [this])].indexOf(this); }, get form() { return this.closest('select')?.form ?? null; },
});
G.Option = function Option(text = '', value, defaultSelected = false, selected = false) {
  const e = document.createElement('option'); if (text) e.textContent = text; if (value !== undefined) e.value = value; if (defaultSelected) e.defaultSelected = true; if (selected) e.selected = true; return e;
};
G.Option.prototype = HTMLOptionElement.prototype;
html('HTMLOptGroupElement', { disabled: flag('disabled'), label: text('label') });
const illegal = () => { throw new TypeError('Illegal invocation'); };
// La lista de opciones de cada `<select>` es siempre la misma, y en ella se puede escribir.
const optionLists = new WeakMap(), listOwners = new WeakMap();
const optionsOf = (select) => {
  let list = optionLists.get(select);
  if (!list) {
    optionLists.set(select, list = Object.setPrototypeOf(faro.optionList(select), HTMLOptionsCollection.prototype));
    listOwners.set(list, select);
  }
  return list;
};
const ownerOf = (list) => listOwners.get(list) ?? illegal();
const { get: countOf } = Object.getOwnPropertyDescriptor(HTMLCollection.prototype, 'length');
const addOption = (select, option, before) => {
  if (!faro.isElement(option) || (option.localName !== 'option' && option.localName !== 'optgroup')) throw new TypeError("Failed to execute 'add' on 'HTMLSelectElement': The provided value is not of type '(HTMLOptGroupElement or HTMLOptionElement)'.");
  // Por número entra junto a la de ese puesto, esté en un grupo o no; con un elemento, como Chromium, tiene que ser hijo de la lista.
  let at = null, parent = select;
  if (faro.isElement(before)) {
    if (before.parentNode !== select) faro.fail('NotFoundError', "Failed to execute 'add' on 'HTMLSelectElement': The node before which the new node is to be inserted is not a child of this node.");
    at = before;
  } else if (before !== null && before !== undefined) {
    at = optionsOf(select)[before | 0] ?? null;
    parent = at?.parentNode ?? select;
  }
  // La que estaba elegida lo sigue estando, aunque la nueva entre delante. Al final no le quita el sitio a ninguna.
  const chosen = !at || select.multiple || option.selected ? null : faro.selected(select);
  parent.insertBefore(option, at);
  if (chosen) faro.select(select, chosen);
};
/** Alargar la lista pone opciones vacías. Chromium no pasa de cien mil. */
const resize = (select, length) => {
  const list = optionsOf(select);
  length >>>= 0;
  if (length > 100000) return;
  for (let n = list.length; n > length; n--) list[n - 1].remove();
  if (length > list.length) {
    const more = document.createDocumentFragment();
    for (let n = list.length; n < length; n++) more.append(document.createElement('option'));
    select.append(more);
  }
};
const HTMLOptionsCollection = faro.closed('HTMLOptionsCollection', HTMLCollection, {
  get length() { return countOf.call(this); }, set length(n) { resize(ownerOf(this), n); },
  get selectedIndex() { return ownerOf(this).selectedIndex; }, set selectedIndex(i) { ownerOf(this).selectedIndex = i; },
  add(option, before = null) { addOption(ownerOf(this), option, before); },
  remove(i) { ownerOf(this); this[i | 0]?.remove(); },
});
faro.hook('setOption', (list, i, option) => {
  const select = ownerOf(list);
  if (option === null || option === undefined) { list[i]?.remove(); return; }
  if (!faro.isElement(option) || option.localName !== 'option') throw new TypeError("Failed to set an indexed property on 'HTMLOptionsCollection': parameter 2 is not of type 'HTMLOptionElement'.");
  if (i >= list.length) { resize(select, i); select.append(option); } else if (list[i] !== option) list[i].replaceWith(option);
});
html('HTMLSelectElement', { ...field, multiple: flag('multiple'), size: int('size', 0, 0) }, HTMLElement, validates, {
   get type() { return this.multiple ? 'select-multiple' : 'select-one'; }, get options() { return optionsOf(this); }, get length() { return this.options.length; }, set length(n) { resize(this, n); },
  get selectedIndex() { const o = faro.selected(this); return o ? [...this.options].indexOf(o) : -1; }, set selectedIndex(i) { const o = this.options[i] ?? null; faro.select(this, o); if (o) faro.picked(this, o); },
  get selectedOptions() { return [...this.options].filter((o) => o.selected); },
  get value() { return faro.value(this); }, set value(v) { const o = [...this.options].find((o) => o.value === String(v)) ?? null; faro.select(this, o); if (o) faro.picked(this, o); },
  add(o, before = null) { addOption(this, o, before); },
  remove(i) { i === undefined ? Element.prototype.remove.call(this) : this.options[i]?.remove(); }, item(i) { return this.options[i] ?? null; }, namedItem(n) { return this.options.namedItem(n); },
  [Symbol.iterator]() { return this.options[Symbol.iterator](); }, showPicker() { faro.showPicker(this); },
});
html('HTMLDataListElement', {}, HTMLElement, { get options() { return faro.collection(this, 'options'); } });
const defaults = new WeakMap();
html('HTMLOutputElement', { name: text('name'), htmlFor: { get() { return faro.tokens(this, 'for'); }, set(v) { this.setAttribute('for', v); } } }, HTMLElement, validates, {  get type() { return 'output'; }, get value() { return this.textContent; }, set value(v) { if (!defaults.has(this)) defaults.set(this, this.textContent); this.textContent = v; }, get defaultValue() { return defaults.get(this) ?? this.textContent; } });
html('HTMLFieldSetElement', common, HTMLElement, validates, {  get type() { return 'fieldset'; }, get elements() { return faro.collection(this, 'fields'); } });
html('HTMLLegendElement', {}, HTMLElement, { get form() { return this.closest('form'); } });
const labelable = (e) => e && (['BUTTON', 'METER', 'OUTPUT', 'PROGRESS', 'SELECT', 'TEXTAREA'].includes(e.tagName) || (e.tagName === 'INPUT' && e.type !== 'hidden') || e.constructor?.formAssociated);
html('HTMLLabelElement', { htmlFor: text('for') }, HTMLElement, {
  get control() { const id = this.getAttribute('for'); const e = id === null ? [...this.querySelectorAll('*')].find(labelable) : this.getRootNode().getElementById?.(id); return labelable(e) ? e : null; },
  get form() { return this.control?.form ?? null; },
});
const real = (name, other) => faro.reflect.float(name, other);
/** Las `<label>` de un control. */
function labelsOf(control) { return faro.fixedList([...control.getRootNode().querySelectorAll('label')].filter((l) => l.control === control)); }
html('HTMLProgressElement', { value: { get() { return Math.min(Math.max(parseFloat(this.getAttribute('value')) || 0, 0), this.max); }, set(v) { this.setAttribute('value', v); } }, max: { get() { const n = parseFloat(this.getAttribute('max')); return n > 0 ? n : 1; }, set(v) { this.setAttribute('max', v); } } }, HTMLElement, { get position() { return this.hasAttribute('value') ? this.value / this.max : -1; }, get labels() { return labelsOf(this); } });
html('HTMLMeterElement', { value: real('value', 0), min: real('min', 0), max: real('max', 1), low: real('low', 0), high: real('high', 1), optimum: real('optimum', 0.5) }, HTMLElement, { get labels() { return labelsOf(this); } });

// ---------------------------------------------------------------------- FormData

class FormData {
  #list = [];
  static { faro.isForm = (v) => v !== null && typeof v === 'object' && #list in v; faro.pairs(this, (o) => (faro.isForm(o) ? o.#list : undefined)); }
  constructor(form, submitter) {
    if (form === undefined) return;
    if (!faro.isElement(form) || form.localName !== 'form') throw new TypeError("Failed to construct 'FormData': parameter 1 is not of type 'HTMLFormElement'.");
    this.#list = entries(form, submitter);
    faro.fire(form, 'formdata', faro.Events.FormDataEvent, { formData: this, bubbles: true });
  }
  static #value = (v, name) => { const d = faro.blobData(v); return d ? faro.peek(v, 'File') && name === undefined ? v : new File([v], name ?? d.name ?? 'blob', { type: d.type, lastModified: d.at }) : String(v); };
  append(n, v, name) { this.#list.push([String(n), FormData.#value(v, name)]); }
  delete(n) { this.#list = this.#list.filter(([k]) => k !== String(n)); }
  get(n) { return this.#list.find(([k]) => k === String(n))?.[1] ?? null; }
  getAll(n) { return this.#list.filter(([k]) => k === String(n)).map(([, v]) => v); }
  has(n) { return this.#list.some(([k]) => k === String(n)); }
  set(n, v, name) { n = String(n); const at = this.#list.findIndex(([k]) => k === n), pair = [n, FormData.#value(v, name)]; if (at < 0) this.#list.push(pair); else { this.#list[at] = pair; this.#list = this.#list.filter(([k], i) => k !== n || i === at); } }
}
faro.expose(FormData);
/** Lo que manda un formulario (HTML §4.10.21.4). */
const entries = (form, submitter) => {
  const out = [];
  for (const e of faro.formControls(form)) {
    if (e.matches(':disabled') || e.closest('datalist') || ['FIELDSET', 'OUTPUT', 'OBJECT'].includes(e.tagName)) continue;
    const { name, type } = e;
    if ((e.tagName === 'BUTTON' || ['submit', 'reset', 'button', 'image'].includes(type)) && e !== submitter) continue;
    if (!name || (['checkbox', 'radio'].includes(type) && !e.checked)) continue;
    if (e.tagName === 'SELECT') { for (const o of e.selectedOptions) if (!o.disabled) out.push([name, o.value]); } else if (type === 'file') { if (e.files.length) for (const f of e.files) out.push([name, f]); else out.push([name, new File([], '', { type: 'application/octet-stream' })]); } else out.push([name, e.tagName === 'TEXTAREA' ? e.value.split('\n').join('\r\n') : e.value]);
  }
  for (const e of form.querySelectorAll('*')) if (faro.formValues.has(e) && e.getAttribute('name')) { const v = faro.formValues.get(e); if (v !== null) out.push([e.getAttribute('name'), v]); }
  return out;
};
faro.multipart = (list) => {
  const line = '----WebKitFormBoundary' + faro.btoa(faro.random(12)).split('+').join('A').split('/').join('B');
  const quote = (s) => s.split('"').join('%22').split('\r').join('%0D').split('\n').join('%0A');
  let body = '';
  for (const [n, v] of list) {
    const d = faro.blobData(v);
    body += faro.encodeUtf8(`--${line}\r\nContent-Disposition: form-data; name="${quote(n)}"${d ? `; filename="${quote(d.name)}"\r\nContent-Type: ${d.type || 'application/octet-stream'}` : ''}\r\n\r\n`) + (d ? d.bytes : faro.encodeUtf8(v)) + '\r\n';
  }
  return [body + `--${line}--\r\n`, 'multipart/form-data; boundary=' + line];
};

// ---------------------------------------------------------------------- form

const controls = new WeakMap();
/** Los campos que se llaman igual. Solo los botones de opción tienen un valor entre todos. */
const radios = (list) => { const out = []; for (let i = 0; i < list.length; i++) if (list[i].localName === 'input' && list[i].type === 'radio') out.push(list[i]); return out; };
const RadioNodeList = faro.closed('RadioNodeList', NodeList, {
  get value() { return radios(this).find((e) => e.checked)?.value ?? ''; },
  set value(v) { v = String(v); const e = radios(this).find((e) => e.value === v); if (e) e.checked = true; },
});
faro.hook('radioList', (list) => Object.setPrototypeOf(list, RadioNodeList.prototype));
/** El campo con ese `id` o `name`; si hay varios, todos. */
const find = faro.formField;
const formOf = new WeakMap(), fieldsOf = (list) => faro.formControls(formOf.get(list) ?? illegal());
const HTMLFormControlsCollection = faro.closed('HTMLFormControlsCollection', HTMLCollection, {
  get length() { return fieldsOf(this).length; },
  item(i) { return fieldsOf(this)[i >>> 0] ?? null; },
  namedItem(name) { return find(formOf.get(this) ?? illegal(), String(name)); },
  [Symbol.iterator]() { return fieldsOf(this)[Symbol.iterator](); },
});
const isIndex = (k) => k !== '' && String(k >>> 0) === k;
const elements = (form) => {
  if (!controls.has(form)) {
    // Lo del prototipo va antes que un campo que se llame igual.
    const list = new Proxy(Object.create(HTMLFormControlsCollection.prototype), {
      get(t, k, r) { if (typeof k !== 'string' || k in t) return Reflect.get(t, k, r); return isIndex(k) ? faro.formControls(form)[k] : find(form, k) ?? undefined; },
      has: (t, k) => Reflect.has(t, k) || (typeof k === 'string' && (isIndex(k) ? k < faro.formControls(form).length : !!find(form, k))),
      ownKeys: () => faro.formControls(form).map((_, i) => String(i)),
      getOwnPropertyDescriptor(t, k) { const value = typeof k === 'string' ? faro.formControls(form)[k] : undefined; return value && { value, enumerable: true, configurable: true }; },
    });
    formOf.set(list, form);
    controls.set(form, list);
  }
  return controls.get(form);
};
const HTMLFormElement = html('HTMLFormElement', {
  name: text('name'), target: text('target'), method: choice('method', ['get', 'post', 'dialog'], 'get'), enctype: choice('enctype', ['application/x-www-form-urlencoded', 'multipart/form-data', 'text/plain'], 'application/x-www-form-urlencoded'), noValidate: flag('novalidate'), autocomplete: text('autocomplete'), acceptCharset: text('accept-charset'),
  action: { get() { return this.getAttribute('action') ? faro.url(this.getAttribute('action'), faro.baseUrl())?.[0] ?? '' : location.href; }, set(v) { this.setAttribute('action', v); } },
}, HTMLElement, {
  get elements() { return elements(this); }, get length() { return faro.formLength(this); },
  checkValidity() { return faro.formControls(this).filter((e) => !e.checkValidity?.()).length === 0; },
  reportValidity() { const bad = faro.formControls(this).filter((e) => !e.checkValidity()); bad[0]?.focus(); return !bad.length; },
  submit() { send(this, null); }, requestSubmit(by = null) { request(this, by); },
  reset() { if (faro.fire(this, 'reset', Event, { bubbles: true, cancelable: true })) for (const e of faro.formControls(this)) e.tagName === 'OUTPUT' ? defaults.has(e) && (e.textContent = defaults.get(e)) : faro.resetField(e); },
});
Object.defineProperty(HTMLFormElement.prototype, Symbol.iterator, { value: Array.prototype.values, configurable: true, writable: true });
const request = (form, by) => {
  if (!form.isConnected) return;
  if (!form.noValidate && !by?.formNoValidate && !form.reportValidity()) return;
  if (faro.fire(form, 'submit', faro.Events.SubmitEvent, { submitter: by, bubbles: true, cancelable: true })) send(form, by);
};
faro.requestSubmit = request;
const send = (form, by) => {
  const own = (name, other) => (by?.hasAttribute('form' + name) ? by.getAttribute('form' + name) : other), method = own('method', form.method).toLowerCase();
  if (method === 'dialog') { form.closest('dialog')?.close(by?.value); return; }
  if (faro.forbids('forms')) { faro.log('error', "Blocked form submission because the form's frame is sandboxed and the 'allow-forms' permission is not set."); return; }
  const where = faro.targetOf(form, own('target', form.getAttribute('target')));
  const data = [...new FormData(form, by)], action = by?.hasAttribute('formaction') ? by.formAction : form.action, plain = data.map(([k, v]) => [k, typeof v === 'string' ? v : v.name]);
  if (method !== 'post') { faro.navigate(faro.changeUrl(action, 'search', faro.writeQuery(plain))?.[0] ?? action, null, null, where); return; }
  const [body, type] = own('enctype', form.enctype) === 'multipart/form-data' ? faro.multipart(data) : [faro.writeQuery(plain), 'application/x-www-form-urlencoded'];
  faro.navigate(action, body, type, where);
};

// ---------------------------------------------------------------------- lo que hacen al pulsarlos

const tell = (e) => { faro.fire(e, 'input', Event, { bubbles: true, composed: true }); faro.fire(e, 'change', Event, { bubbles: true }); };
const changed = (e) => { if (e.isConnected) tell(e); };
faro.changed = changed;
/** El de archivos avisa aunque no esté en la página, que es como más se usa. */
faro.chosen = tell;
faro.hook('beforeClick', (event, e) => {
  // Las casillas cambian antes de avisar, y si alguien cancela el suceso se vuelve atrás.
  if (e.tagName !== 'INPUT' || e.matches(':disabled')) return undefined;
  if (e.type === 'checkbox') { const old = { checked: e.checked, indeterminate: e.indeterminate }; e.indeterminate = false; e.checked = !old.checked; return old; }
  if (e.type === 'radio') { const old = { group: faro.radioGroup(e).find((o) => o.checked) ?? null, checked: e.checked }; e.checked = true; return old; }
  return undefined;
});
let isRelayed = false;
faro.hook('afterClick', (event, e, old, isCanceled) => {
  if (old) {
    if (isCanceled) { if (e.type === 'checkbox') Object.assign(e, old); else { e.checked = old.checked; if (old.group) old.group.checked = true; } } else if (e.type === 'checkbox' || !old.checked) changed(e);
    return;
  }
  if (isCanceled) return;
  if (e.tagName === 'LABEL') {
    const to = e.control, from = event.target;
    if (!to || isRelayed || to.contains(from) || (from !== e && from.closest('a[href],button,input,select,textarea') && e.contains(from.closest('a[href],button,input,select,textarea')))) return;
    isRelayed = true;
    try { const own = event.isTrusted && faro.focusTarget(to); if (own) faro.focus(own); to.click(); } finally { isRelayed = false; }
    return;
  }
  if (e.tagName === 'SUMMARY') { if (faro.isSummary(e)) toggle(e.parentElement); return; }
  // Sin `<summary>` propio, el que se ve lo pone el navegador: es la primera línea.
  if (e.tagName === 'DETAILS' && event.target === e && ![...e.children].some((c) => c.tagName === 'SUMMARY')) { if (event.clientY - e.getBoundingClientRect().top < 1.3 * parseFloat(getComputedStyle(e).fontSize)) toggle(e); return; }
  if (e.tagName === 'A' || e.tagName === 'AREA' || e.tagName === 'a') { faro.follow(e, event); return; }
  if (e.matches(':disabled')) return;
  if (e.tagName === 'INPUT' && e.type === 'file') { if (faro.isActivated()) faro.openFiles(e); return; }
  if (e.tagName === 'INPUT' && e.type === 'color') { if (faro.isActivated()) faro.openPicker(e); return; }
  // Dentro de un formulario, mandar algo a otro elemento no lo envía, y hay que decir que el botón no es de enviar.
  const commands = e.tagName === 'BUTTON' && e.commandForElement;
  if (commands && !(faro.form(e) && e.getAttribute('type')?.toLowerCase() !== 'button')) { command(commands, e); return; }
  const target = e.tagName === 'BUTTON' && e.popoverTargetElement;
  if (target) { const open = target.matches(':popover-open'), how = e.popoverTargetAction; if (how === 'toggle' || (how === 'show') !== open) faro.togglePopover(target, !open, e); return; }
  const form = faro.form(e);
  if (form && (e.type === 'submit' || e.type === 'image')) request(form, e); else if (form && e.type === 'reset') form.reset();
});
/** Lo que manda un botón a otro elemento. */
const command = (to, source) => {
  const what = source.command, isOpen = () => to.matches(':popover-open');
  if (!what || !faro.fire(to, 'command', faro.Events.CommandEvent, { command: what, source, cancelable: true, composed: true })) return;
  if (what.endsWith('-popover')) { if (to.popover !== null && (what[0] === 't' || (what[0] === 's') !== isOpen())) faro.togglePopover(to, !isOpen(), source); return; }
  if (to.tagName !== 'DIALOG') return;
  const value = source.getAttribute('value') ?? undefined;
  if (what === 'show-modal') { if (!to.open) to.showModal(); } else if (what === 'close') to.close(value); else if (what === 'request-close' && to.open) to.requestClose(value);
};
const toggle = (d) => {
  const open = !d.open;
  if (open && d.name) for (const other of d.getRootNode().querySelectorAll('details[open]')) if (other !== d && other.name === d.name) other.open = false;
  d.open = open;
};
/** Si se abre y se cierra antes de contarlo, se cuenta una sola vez, desde el principio hasta el final. */
const toggles = new WeakMap();
faro.hook('toggled', (d, isOpen) => {
  const newState = isOpen ? 'open' : 'closed', known = toggles.get(d);
  if (known) { known.newState = newState; return; }
  const about = { oldState: isOpen ? 'closed' : 'open', newState };
  toggles.set(d, about);
  faro.queueTask(() => { toggles.delete(d); faro.fire(d, 'toggle', faro.Events.ToggleEvent, about); });
});
