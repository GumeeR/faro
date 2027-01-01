// Los formularios: sus campos, la validación, el envío y lo que pasa al pulsar.
const G = globalThis, { text, flag, int, link, choice } = faro.reflect, { html } = faro;

// ---------------------------------------------------------------------- validación

const FLAGS = ['valueMissing', 'typeMismatch', 'patternMismatch', 'tooLong', 'tooShort', 'rangeUnderflow', 'rangeOverflow', 'stepMismatch', 'badInput', 'customError'];
const custom = new WeakMap();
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
  get labels() { return [...this.getRootNode().querySelectorAll('label')].filter((l) => l.control === this); },
};

// ---------------------------------------------------------------------- campos

const TEXT = ['text', 'search', 'tel', 'url', 'email', 'password', 'number', 'date', 'month', 'week', 'time', 'datetime-local', 'range', 'color'];
const TYPES = [...TEXT, 'hidden', 'checkbox', 'radio', 'file', 'submit', 'image', 'reset', 'button'];
const selecting = {
  get selectionStart() { return faro.selection(this)[0]; }, set selectionStart(v) { this.setSelectionRange(v, Math.max(v, this.selectionEnd)); },
  get selectionEnd() { return faro.selection(this)[1]; }, set selectionEnd(v) { this.setSelectionRange(this.selectionStart, v); },
  get selectionDirection() { return 'none'; }, set selectionDirection(v) {},
  setSelectionRange(from, to) { const n = this.value.length; faro.setSelection(this, Math.min(from ?? 0, n), Math.min(to ?? 0, n)); },
  select() { faro.setSelection(this, 0, this.value.length); if (faro.isFocusable(this)) this.focus(); faro.fire(this, 'select', Event, { bubbles: true }); },
  setRangeText(s, from = this.selectionStart, to = this.selectionEnd, how = 'preserve') {
    const v = this.value; this.value = v.slice(0, from) + s + v.slice(to);
    const end = from + String(s).length;
    how === 'select' ? this.setSelectionRange(from, end) : this.setSelectionRange(how === 'start' ? from : end, how === 'start' ? from : end);
  },
};
const common = { name: text('name'), disabled: flag('disabled') };
const field = { ...common, required: flag('required'), autocomplete: text('autocomplete') };
const submits = {
  formAction: { get() { return this.hasAttribute('formaction') ? faro.url(this.getAttribute('formaction'), faro.baseUrl())?.[0] ?? '' : location.href; }, set(v) { this.setAttribute('formaction', v); } },
  formMethod: choice('formmethod', ['get', 'post', 'dialog']), formEnctype: text('formenctype'), formTarget: text('formtarget'), formNoValidate: flag('formnovalidate'),
};
const files = new WeakMap();
class FileList extends Array { item(i) { return this[i] ?? null; } }
faro.expose(FileList);
html('HTMLInputElement', {
  ...field, ...submits, type: choice('type', TYPES, 'text'), defaultValue: text('value'), defaultChecked: flag('checked'), placeholder: text('placeholder'), min: text('min'), max: text('max'), step: text('step'),
  pattern: text('pattern'), readOnly: flag('readonly'), multiple: flag('multiple'), accept: text('accept'), alt: text('alt'), src: link('src'), size: int('size', 20, 1), minLength: int('minlength', -1, 0), maxLength: int('maxlength', -1, 0), dirName: text('dirname'),
}, HTMLElement, validates, selecting, {
  
  get value() { return this.type === 'file' ? (this.files[0] ? 'C:\\fakepath\\' + this.files[0].name : '') : faro.value(this); },
  set value(v) {
    v = v === null ? '' : String(v);
    if (this.type === 'file') { if (v) faro.fail('InvalidStateError', "Failed to set the 'value' property on 'HTMLInputElement': This input element accepts a filename, which may only be programmatically set to the empty string."); files.delete(this); return; }
    TEXT.includes(this.type) ? faro.setValue(this, v) : this.setAttribute('value', v);
  },
  get checked() { return faro.checked(this); }, set checked(v) { faro.setChecked(this, !!v); },
  get indeterminate() { return faro.indeterminate(this); }, set indeterminate(v) { faro.setIndeterminate(this, !!v); },
  get valueAsNumber() { return faro.valueAs.number(this); }, set valueAsNumber(v) { faro.valueAs.setNumber(this, v); },
  get valueAsDate() { return faro.valueAs.date(this); }, set valueAsDate(d) { faro.valueAs.setDate(this, d); },
  get list() { const id = this.getAttribute('list'), e = id ? this.getRootNode().getElementById?.(id) : null; return e?.tagName === 'DATALIST' ? e : null; },
  get files() { if (this.type !== 'file') return null; if (!files.has(this)) files.set(this, new FileList()); return files.get(this); }, set files(v) { files.set(this, v); },
  stepUp(n = 1) { faro.valueAs.step(this, 'stepUp', n); }, stepDown(n = 1) { faro.valueAs.step(this, 'stepDown', n); }, showPicker() { faro.showPicker(this); },
});
html('HTMLTextAreaElement', { ...field, placeholder: text('placeholder'), readOnly: flag('readonly'), rows: int('rows', 2, 1), cols: int('cols', 20, 1), minLength: int('minlength', -1, 0), maxLength: int('maxlength', -1, 0), wrap: text('wrap') }, HTMLElement, validates, selecting, {
   get type() { return 'textarea'; }, get textLength() { return this.value.length; },
  get value() { return faro.value(this); }, set value(v) { faro.setValue(this, v === null ? '' : String(v)); },
  get defaultValue() { return this.textContent; }, set defaultValue(v) { this.textContent = v; },
});
/** Los que se eligen con JavaScript, que pueden no tener nombre. */
const popovers = new WeakMap();
html('HTMLButtonElement', {
  ...common, ...submits, type: choice('type', ['submit', 'reset', 'button'], 'submit'), value: text('value'), popoverTargetAction: choice('popovertargetaction', ['toggle', 'show', 'hide'], 'toggle'),
}, HTMLElement, validates, {
  get popoverTargetElement() { const set = popovers.get(this)?.deref(), id = this.getAttribute('popovertarget'); return set?.isConnected ? set : id ? this.getRootNode().getElementById(id) : null; },
  set popoverTargetElement(e) {
    if (e != null && !faro.isElement(e)) throw new TypeError("Failed to set the 'popoverTargetElement' property on 'HTMLButtonElement': Failed to convert value to 'Element'.");
    if (e == null) { popovers.delete(this); this.removeAttribute('popovertarget'); } else { this.setAttribute('popovertarget', ''); popovers.set(this, new WeakRef(e)); }
  },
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
html('HTMLSelectElement', { ...field, multiple: flag('multiple'), size: int('size', 0, 0) }, HTMLElement, validates, {
   get type() { return this.multiple ? 'select-multiple' : 'select-one'; }, get options() { return faro.collection(this, 'options'); }, get length() { return this.options.length; }, set length(n) { while (this.length > n) this.options[this.length - 1].remove(); },
  get selectedIndex() { const o = faro.selected(this); return o ? [...this.options].indexOf(o) : -1; }, set selectedIndex(i) { const o = this.options[i] ?? null; faro.select(this, o); if (o) faro.picked(this, o); },
  get selectedOptions() { return [...this.options].filter((o) => o.selected); },
  get value() { return faro.value(this); }, set value(v) { const o = [...this.options].find((o) => o.value === String(v)) ?? null; faro.select(this, o); if (o) faro.picked(this, o); },
  add(o, before = null) { const at = typeof before === 'number' ? this.options[before] ?? null : before; (at?.parentNode ?? this).insertBefore(o, at); },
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
html('HTMLProgressElement', { value: { get() { return Math.min(Math.max(parseFloat(this.getAttribute('value')) || 0, 0), this.max); }, set(v) { this.setAttribute('value', v); } }, max: { get() { const n = parseFloat(this.getAttribute('max')); return n > 0 ? n : 1; }, set(v) { this.setAttribute('max', v); } } }, HTMLElement, { get position() { return this.hasAttribute('value') ? this.value / this.max : -1; } });
html('HTMLMeterElement', { value: real('value', 0), min: real('min', 0), max: real('max', 1), low: real('low', 0), high: real('high', 1), optimum: real('optimum', 0.5) });

// ---------------------------------------------------------------------- FormData

class FormData {
  #list = [];
  constructor(form, submitter) {
    if (form === undefined) return;
    if (!(form instanceof HTMLFormElement)) throw new TypeError("Failed to construct 'FormData': parameter 1 is not of type 'HTMLFormElement'.");
    this.#list = entries(form, submitter);
    faro.fire(form, 'formdata', G.FormDataEvent, { formData: this, bubbles: true });
  }
  static #value = (v, name) => (v instanceof Blob ? (v instanceof File && name === undefined ? v : new File([v], name ?? 'blob', { type: v.type })) : String(v));
  append(n, v, name) { this.#list.push([String(n), FormData.#value(v, name)]); }
  delete(n) { this.#list = this.#list.filter(([k]) => k !== String(n)); }
  get(n) { return this.#list.find(([k]) => k === String(n))?.[1] ?? null; }
  getAll(n) { return this.#list.filter(([k]) => k === String(n)).map(([, v]) => v); }
  has(n) { return this.#list.some(([k]) => k === String(n)); }
  set(n, v, name) { n = String(n); const at = this.#list.findIndex(([k]) => k === n), pair = [n, FormData.#value(v, name)]; if (at < 0) this.#list.push(pair); else { this.#list[at] = pair; this.#list = this.#list.filter(([k], i) => k !== n || i === at); } }
  forEach(f, self) { for (const [k, v] of this) f.call(self, v, k, this); }
  *entries() { yield* this.#list.map((p) => [...p]); } *keys() { for (const [k] of this.#list) yield k; } *values() { for (const [, v] of this.#list) yield v; }
}
FormData.prototype[Symbol.iterator] = FormData.prototype.entries;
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
  for (const [n, v] of list)
    body += faro.encodeUtf8(`--${line}\r\nContent-Disposition: form-data; name="${quote(n)}"${v instanceof Blob ? `; filename="${quote(v.name)}"\r\nContent-Type: ${v.type || 'application/octet-stream'}` : ''}\r\n\r\n`) + (v instanceof Blob ? faro.bytesOf(v) : faro.encodeUtf8(v)) + '\r\n';
  return [body + `--${line}--\r\n`, 'multipart/form-data; boundary=' + line];
};

// ---------------------------------------------------------------------- form

const controls = new WeakMap();
class HTMLFormControlsCollection extends HTMLCollection {}
class RadioNodeList extends NodeList {}
faro.expose(HTMLFormControlsCollection, RadioNodeList);
const elements = (form) => {
  if (!controls.has(form)) {
    const find = (k) => { const all = faro.formControls(form).filter((e) => e.id === k || e.getAttribute('name') === k); return all.length > 1 ? Object.assign(all, { get value() { return all.find((e) => e.checked)?.value ?? ''; }, set value(v) { for (const e of all) e.checked = e.value === v; } }) : all[0]; };
    const methods = { item: (i) => faro.formControls(form)[i] ?? null, namedItem: (n) => find(n) ?? null, [Symbol.iterator]: () => faro.formControls(form)[Symbol.iterator]() };
    controls.set(form, new Proxy(Object.create(HTMLFormControlsCollection.prototype), {
      get(t, k) { if (k === 'length') return faro.formControls(form).length; if (Object.hasOwn(methods, k)) return methods[k]; if (typeof k !== 'string') return t[k]; return k !== '' && String(k >>> 0) === k ? faro.formControls(form)[k] : find(k) ?? t[k]; },
      has: (t, k) => typeof k === 'string' && (k in Object(faro.formControls(form)) || !!find(k)),
      ownKeys: () => faro.formControls(form).map((_, i) => String(i)),
      getOwnPropertyDescriptor(t, k) { const value = typeof k === 'string' ? faro.formControls(form)[k] : undefined; return value && { value, enumerable: true, configurable: true }; },
    }));
  }
  return controls.get(form);
};
const HTMLFormElement = html('HTMLFormElement', {
  name: text('name'), target: text('target'), method: choice('method', ['get', 'post', 'dialog'], 'get'), enctype: choice('enctype', ['application/x-www-form-urlencoded', 'multipart/form-data', 'text/plain'], 'application/x-www-form-urlencoded'), noValidate: flag('novalidate'), autocomplete: text('autocomplete'), acceptCharset: text('accept-charset'),
  action: { get() { return this.getAttribute('action') ? faro.url(this.getAttribute('action'), faro.baseUrl())?.[0] ?? '' : location.href; }, set(v) { this.setAttribute('action', v); } },
}, HTMLElement, {
  get elements() { return elements(this); }, get length() { return faro.formControls(this).length; }, [Symbol.iterator]() { return faro.formControls(this)[Symbol.iterator](); },
  checkValidity() { return faro.formControls(this).filter((e) => !e.checkValidity?.()).length === 0; },
  reportValidity() { const bad = faro.formControls(this).filter((e) => !e.checkValidity()); bad[0]?.focus(); return !bad.length; },
  submit() { send(this, null); }, requestSubmit(by = null) { request(this, by); },
  reset() { if (faro.fire(this, 'reset', Event, { bubbles: true, cancelable: true })) for (const e of faro.formControls(this)) e.tagName === 'OUTPUT' ? defaults.has(e) && (e.textContent = defaults.get(e)) : faro.resetField(e); },
});
// `formulario.campo` es lo mismo que `formulario.elements.campo`. El prototipo solo se mira cuando nadie más tiene la propiedad.
// El propio prototipo también hereda de `Element`, y preguntarle por su etiqueta es un error.
const isForm = (o) => { try { return o instanceof HTMLFormElement && o.tagName === 'FORM'; } catch { return false; } };
Object.setPrototypeOf(HTMLFormElement.prototype, new Proxy(HTMLElement.prototype, {
  get(t, k, r) { if (typeof k === 'string' && !(k in t) && isForm(r)) { const e = String(k >>> 0) === k ? faro.formControls(r)[k] : elements(r).namedItem(k); if (e) return e; } return Reflect.get(t, k, r); },
}));
const request = (form, by) => {
  if (!form.isConnected) return;
  if (!form.noValidate && !by?.formNoValidate && !form.reportValidity()) return;
  if (faro.fire(form, 'submit', G.SubmitEvent, { submitter: by, bubbles: true, cancelable: true })) send(form, by);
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

const changed = (e) => { if (e.isConnected) { faro.fire(e, 'input', Event, { bubbles: true, composed: true }); faro.fire(e, 'change', Event, { bubbles: true }); } };
faro.changed = changed;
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
    try { if (event.isTrusted && faro.isFocusable(to)) faro.focus(to); to.click(); } finally { isRelayed = false; }
    return;
  }
  if (e.tagName === 'SUMMARY') { const d = e.parentElement; if (d?.tagName === 'DETAILS' && [...d.children].find((c) => c.tagName === 'SUMMARY') === e) toggle(d); return; }
  // Sin `<summary>` propio, el que se ve lo pone el navegador: es la primera línea.
  if (e.tagName === 'DETAILS' && event.target === e && ![...e.children].some((c) => c.tagName === 'SUMMARY')) { if (event.clientY - e.getBoundingClientRect().top < 1.3 * parseFloat(getComputedStyle(e).fontSize)) toggle(e); return; }
  if (e.tagName === 'A' || e.tagName === 'AREA' || e.tagName === 'a') { faro.follow(e, event); return; }
  if (e.matches(':disabled')) return;
  if (e.tagName === 'INPUT' && e.type === 'file') { if (faro.isActivated()) faro.openFiles(e); return; }
  if (e.tagName === 'INPUT' && e.type === 'color') { if (faro.isActivated()) faro.openPicker(e); return; }
  const target = e.tagName === 'BUTTON' && e.popoverTargetElement;
  if (target) { const open = target.matches(':popover-open'), how = e.popoverTargetAction; if (how === 'toggle' || (how === 'show') !== open) faro.togglePopover(target, !open); return; }
  const form = faro.form(e);
  if (form && (e.type === 'submit' || e.type === 'image')) request(form, e); else if (form && e.type === 'reset') form.reset();
});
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
  faro.queueTask(() => { toggles.delete(d); faro.fire(d, 'toggle', G.ToggleEvent, about); });
});
