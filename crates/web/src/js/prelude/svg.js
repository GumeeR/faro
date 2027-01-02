// El modelo de objetos de SVG: longitudes, transformaciones, puntos y listas que son otra forma de leer y de escribir los atributos.
const G = globalThis, { expose, mixin, fail } = faro, computed = G.getComputedStyle;
const NS = 'http://www.w3.org/2000/svg', XLINK = 'http://www.w3.org/1999/xlink';
const forbidden = (name) => { throw new TypeError(`Failed to construct '${name}': Illegal constructor`); };
/** Una clase que la página no puede crear, con los datos de sus objetos aparte. */
const closed = (name, members = {}, constants) => {
  const c = { [name]: class { constructor() { forbidden(name); } } }[name];
  mixin(c.prototype, members); expose(c); if (constants) faro.constants(c, constants);
  return c;
};
const state = new WeakMap(), of = (o) => { const s = state.get(o); if (!s) throw new TypeError('Illegal invocation'); return s; };
const make = (c, data) => { const o = Object.create(c.prototype); state.set(o, data); return o; };
/** El mismo objeto cada vez que se pregunta por la misma propiedad de un elemento. */
const kept = new WeakMap();
const keep = (e, name, build) => { let own = kept.get(e); if (!own) kept.set(e, own = new Map()); let o = own.get(name); if (!o) own.set(name, o = build(e)); return o; };
const finite = (v, what) => { const n = Number(v); if (!Number.isFinite(n)) throw new TypeError(`Failed to ${what}: The provided float value is non-finite.`); return n; };
/** Como lo escribe Chromium: seis cifras. */
const show = (n) => String(+Number(n).toPrecision(6));
const split = (text) => { const out = []; let word = ''; for (const c of text) if (' \t\n\r\f,'.includes(c)) { if (word) out.push(word); word = ''; } else word += c; if (word) out.push(word); return out; };

// ---------------------------------------------------------------------- longitudes

const UNITS = ['', '', '%', 'em', 'ex', 'px', 'cm', 'mm', 'in', 'pt', 'pc'], PIXELS = [0, 1, 0, 0, 0, 1, 96 / 2.54, 96 / 25.4, 96, 96 / 72, 16];
const readLength = (text) => {
  const clean = String(text).trim(), [n] = faro.svgNumbers(clean);
  if (n === undefined) return null;
  let end = clean.length; while (end && !'0123456789.'.includes(clean[end - 1])) end--;
  const unit = clean.slice(end).toLowerCase(), type = unit ? UNITS.indexOf(unit) : 1;
  return type > 0 && Number.isFinite(+clean.slice(0, end)) ? [type, n] : null;
};
/** Lo que mide el cien por cien: `x` a lo ancho, `y` a lo alto y `r` ni lo uno ni lo otro. */
const whole = (e, axis) => {
  // El de fuera del todo no tiene respecto a qué medirse, y se queda con el número.
  const outer = e?.ownerSVGElement; if (!outer) return e ? 100 : 0;
  let [, , w, h] = faro.svgNumbers(outer.getAttribute('viewBox') ?? '');
  if (!(w > 0 && h > 0)) { const r = faro.rect(outer), zoom = faro.zoomOf(outer); w = r[2] / zoom; h = r[3] / zoom; }
  return axis === 'x' ? w : axis === 'y' ? h : Math.sqrt((w * w + h * h) / 2);
};
const factor = (s, type) => {
  if (type === 2) return whole(s.e, s.axis) / 100;
  if (type !== 3 && type !== 4) return PIXELS[type];
  const size = (s.e?.isConnected && parseFloat(computed(s.e).fontSize)) || 16; return type === 3 ? size : size / 2;
};
const known = (type, what) => { if (!(type >= 1 && type <= 10)) fail('NotSupportedError', `Failed to execute '${what}' on 'SVGLength': Cannot set value with unknown or invalid units (${type}).`); return type; };
const put = (s, type, n) => s.write([type, n]);
const SVGLength = closed('SVGLength', {
  get unitType() { return of(this).read()[0]; },
  get value() { const s = of(this), [type, n] = s.read(); return n * factor(s, type); },
  set value(v) { const s = of(this), type = s.read()[0], by = factor(s, type); put(s, type, by ? finite(v, "set the 'value' property on 'SVGLength'") / by : 0); },
  get valueInSpecifiedUnits() { return of(this).read()[1]; },
  set valueInSpecifiedUnits(v) { const s = of(this); put(s, s.read()[0], finite(v, "set the 'valueInSpecifiedUnits' property on 'SVGLength'")); },
  get valueAsString() { const [type, n] = of(this).read(); return show(n) + UNITS[type]; },
  set valueAsString(v) { const own = readLength(v); if (!own) fail('SyntaxError', `Failed to set the 'valueAsString' property on 'SVGLength': The value provided ('${v}') is invalid.`); put(of(this), ...own); },
  newValueSpecifiedUnits(type, n) { put(of(this), known(type, 'newValueSpecifiedUnits'), finite(n, "execute 'newValueSpecifiedUnits' on 'SVGLength'")); },
  convertToSpecifiedUnits(type) { const s = of(this), px = this.value, by = factor(s, known(type, 'convertToSpecifiedUnits')); put(s, type, by ? px / by : 0); },
}, Object.fromEntries(['UNKNOWN', 'NUMBER', 'PERCENTAGE', 'EMS', 'EXS', 'PX', 'CM', 'MM', 'IN', 'PT', 'PC'].map((n, i) => ['SVG_LENGTHTYPE_' + n, i])));
/** Una longitud suelta, que no es de ningún atributo. */
const looseLength = (own = [1, 0], axis = 'r') => { const s = { axis, read: () => own, write(v) { own = v; s.owner?.(); } }; return make(SVGLength, s); };

const DEG = [0, 1, 1, 180 / Math.PI, 0.9], ANGLES = ['', '', 'deg', 'rad', 'grad'];
const readAngle = (text) => { const clean = String(text).trim(), [n] = faro.svgNumbers(clean); if (n === undefined) return null; const unit = ANGLES.findLastIndex((u) => u && clean.endsWith(u)); return [clean.endsWith('grad') ? 4 : unit > 0 ? unit : 1, n]; };
const SVGAngle = closed('SVGAngle', {
  get unitType() { return of(this).read()[0]; },
  get value() { const [type, n] = of(this).read(); return n * DEG[type]; }, set value(v) { const s = of(this), [type] = s.read(); s.write([type, finite(v, "set the 'value' property on 'SVGAngle'") / DEG[type]]); },
  get valueInSpecifiedUnits() { return of(this).read()[1]; }, set valueInSpecifiedUnits(v) { const s = of(this); s.write([s.read()[0], +v]); },
  get valueAsString() { const [type, n] = of(this).read(); return show(n) + ANGLES[type]; },
  set valueAsString(v) { const own = readAngle(v); if (!own) fail('SyntaxError', `Failed to set the 'valueAsString' property on 'SVGAngle': The value provided ('${v}') is invalid.`); of(this).write(own); },
  newValueSpecifiedUnits(type, n) { if (!(type >= 1 && type <= 4)) fail('NotSupportedError', "Failed to execute 'newValueSpecifiedUnits' on 'SVGAngle': Cannot set value with unknown or invalid units (" + type + ').'); of(this).write([type, +n]); },
  convertToSpecifiedUnits(type) { if (!(type >= 1 && type <= 4)) fail('NotSupportedError', "Failed to execute 'convertToSpecifiedUnits' on 'SVGAngle': Cannot convert to unknown or invalid units (" + type + ').'); of(this).write([type, this.value / DEG[type]]); },
}, { SVG_ANGLETYPE_UNKNOWN: 0, SVG_ANGLETYPE_UNSPECIFIED: 1, SVG_ANGLETYPE_DEG: 2, SVG_ANGLETYPE_RAD: 3, SVG_ANGLETYPE_GRAD: 4 });
const looseAngle = (own = [1, 0]) => make(SVGAngle, { read: () => own, write(v) { own = v; } });

// ---------------------------------------------------------------------- matrices, puntos y rectángulos

const IDENTITY = [1, 0, 0, 1, 0, 0], RAD = Math.PI / 180;
const times = ([a, b, c, d, e, f], [g, h, i, j, k, l]) => [a * g + c * h, b * g + d * h, a * i + c * j, b * i + d * j, a * k + c * l + e, b * k + d * l + f];
const turn = (deg) => { const c = Math.cos(deg * RAD), s = Math.sin(deg * RAD); return [c, s, -s, c, 0, 0]; };
/** Una matriz. `write`, si es la de una transformación, la cambia también en ella. */
const matrix = (cells = IDENTITY, write) => make(SVGMatrix, { cells: [...cells], write });
const SVGMatrix = closed('SVGMatrix', {
  multiply(m) { return matrix(times(of(this).cells, of(m).cells)); },
  inverse() {
    const [a, b, c, d, e, f] = of(this).cells, by = a * d - b * c;
    if (!by) fail('InvalidStateError', "Failed to execute 'inverse' on 'SVGMatrix': The matrix is not invertible.");
    return matrix([d / by, -b / by, -c / by, a / by, (c * f - d * e) / by, (b * e - a * f) / by]);
  },
  translate(x, y) { return matrix(times(of(this).cells, [1, 0, 0, 1, +x, +y])); }, scale(n) { return this.scaleNonUniform(n, n); }, scaleNonUniform(x, y) { return matrix(times(of(this).cells, [+x, 0, 0, +y, 0, 0])); },
  rotate(deg) { return matrix(times(of(this).cells, turn(deg))); },
  rotateFromVector(x, y) { if (!x || !y) fail('InvalidAccessError', "Failed to execute 'rotateFromVector' on 'SVGMatrix': Arguments cannot be zero."); return this.rotate(Math.atan2(y, x) / RAD); },
  flipX() { return this.scaleNonUniform(-1, 1); }, flipY() { return this.scaleNonUniform(1, -1); },
  skewX(deg) { return matrix(times(of(this).cells, [1, 0, Math.tan(deg * RAD), 1, 0, 0])); }, skewY(deg) { return matrix(times(of(this).cells, [1, Math.tan(deg * RAD), 0, 1, 0, 0])); },
});
for (const [i, n] of ['a', 'b', 'c', 'd', 'e', 'f'].entries())
  Object.defineProperty(SVGMatrix.prototype, n, { get() { return of(this).cells[i]; }, set(v) { const s = of(this); s.cells[i] = finite(v, `set the '${n}' property on 'SVGMatrix'`); s.write?.(s.cells); }, enumerable: true, configurable: true });

/** Clases que solo son unos cuantos números con nombre. */
const record = (name, fields, members) => {
  const c = closed(name, members);
  for (const [i, n] of fields.entries())
    Object.defineProperty(c.prototype, n, { get() { return of(this).read()[i]; }, set(v) { const s = of(this), own = [...s.read()]; own[i] = finite(v, `set the '${n}' property on '${name}'`); s.write(own); }, enumerable: true, configurable: true });
  return c;
};
const loose = (c, own) => { const s = { read: () => own, write(v) { own = v; s.owner?.(); } }; return make(c, s); };
const SVGPoint = record('SVGPoint', ['x', 'y'], { matrixTransform(m) { const [a, b, c, d, e, f] = of(m).cells, { x, y } = this; return loose(SVGPoint, [a * x + c * y + e, b * x + d * y + f]); } });
const SVGRect = record('SVGRect', ['x', 'y', 'width', 'height']), SVGNumber = record('SVGNumber', ['value']);

// ---------------------------------------------------------------------- transformaciones

const KINDS = ['', 'matrix', 'translate', 'scale', 'rotate', 'skewX', 'skewY'];
const cellsOf = (type, n) => {
  if (type === 1) return n;
  if (type === 2) return [1, 0, 0, 1, n[0], n[1] ?? 0];
  if (type === 3) return [n[0], 0, 0, n[1] ?? n[0], 0, 0];
  if (type === 4) { const [deg, x = 0, y = 0] = n; return times(times([1, 0, 0, 1, x, y], turn(deg)), [1, 0, 0, 1, -x, -y]); }
  return type === 5 ? [1, 0, Math.tan(n[0] * RAD), 1, 0, 0] : [1, Math.tan(n[0] * RAD), 0, 1, 0, 0];
};
const change = (t, type, n) => { const s = of(t); s.type = type; s.n = n; s.matrix = null; s.owner?.(); };
const transform = (type = 1, n = [...IDENTITY]) => make(SVGTransform, { type, n, matrix: null });
const SVGTransform = closed('SVGTransform', {
  get type() { return of(this).type; }, get angle() { const s = of(this); return s.type >= 4 ? s.n[0] : 0; },
  get matrix() { const s = of(this); return s.matrix ??= matrix(cellsOf(s.type, s.n), (cells) => { s.type = 1; s.n = [...cells]; s.owner?.(); }); },
  setMatrix(m) { change(this, 1, ['a', 'b', 'c', 'd', 'e', 'f'].map((k, i) => +(m?.[k] ?? IDENTITY[i]))); },
  setTranslate(x, y) { change(this, 2, [+x, +y]); }, setScale(x, y) { change(this, 3, [+x, +y]); }, setRotate(deg, x, y) { change(this, 4, +x || +y ? [+deg, +x, +y] : [+deg]); },
  setSkewX(deg) { change(this, 5, [+deg]); }, setSkewY(deg) { change(this, 6, [+deg]); },
}, Object.fromEntries(['UNKNOWN', 'MATRIX', 'TRANSLATE', 'SCALE', 'ROTATE', 'SKEWX', 'SKEWY'].map((n, i) => ['SVG_TRANSFORM_' + n, i])));
const COUNTS = [[], [6], [1, 2], [1, 2], [1, 3], [1], [1]];
const readTransforms = (text) => {
  const out = []; let rest = text;
  for (;;) {
    const open = rest.indexOf('('), close = rest.indexOf(')', open);
    if (open < 0 || close < 0) return split(rest).length ? [] : out;
    const type = KINDS.indexOf(split(rest.slice(0, open)).join(' ')), n = faro.svgNumbers(rest.slice(open + 1, close));
    if (type < 1 || !COUNTS[type].includes(n.length)) return [];
    out.push(transform(type, type === 2 && n.length === 1 ? [n[0], 0] : type === 3 && n.length === 1 ? [n[0], n[0]] : n)); rest = rest.slice(close + 1);
  }
};
const writeTransform = (t) => { const { type, n } = of(t); return `${KINDS[type]}(${n.map(show).join(' ')})`; };

// ---------------------------------------------------------------------- listas

/** Una lista que es un atributo. `read` saca los elementos del texto, `write` escribe uno y `wrong` dice si algo no puede ir en ella. */
const listClass = (name, { read, write, accepts, gap = ' ' }, more = {}) => {
  const reload = (s) => { const now = s.e.getAttribute(s.name) ?? ''; if (now !== s.text) { for (const i of s.items) disown(i); s.items = read(now, s); s.items.forEach((i) => adopt(i, s)); s.text = now; } return s.items; };
  const adopt = (item, s) => { if (typeof item === 'object') of(item).owner = () => save(s); };
  const disown = (item) => { if (typeof item === 'object') of(item).owner = null; };
  const save = (s) => { s.text = s.items.map(write).join(gap); if (s.items.length) s.e.setAttribute(s.name, s.text); else s.e.removeAttribute(s.name); };
  const check = (item, method) => { if (!accepts(item)) throw new TypeError(`Failed to execute '${method}' on '${name}': parameter 1 is not of type '${name.slice(0, -4)}'.`); return typeof item === 'object' && of(item).owner ? copy(item) : item; };
  const copy = (item) => read(write(item), {})[0] ?? item;
  const within = (items, i, method) => { if (i >>> 0 >= items.length) fail('IndexSizeError', `Failed to execute '${method}' on '${name}': The index provided (${i >>> 0}) is greater than ${items.length ? `the maximum bound (${items.length - 1})` : 'or equal to the maximum bound (0)'}.`); return i >>> 0; };
  const c = closed(name, {
    get numberOfItems() { return reload(of(this)).length; }, get length() { return reload(of(this)).length; },
    clear() { const s = of(this); reload(s).forEach(disown); s.items = []; save(s); },
    initialize(item) { const own = check(item, 'initialize'); this.clear(); return this.appendItem(own); },
    getItem(i) { const items = reload(of(this)); return items[within(items, i, 'getItem')]; },
    insertItemBefore(item, i) { const s = of(this), own = check(item, 'insertItemBefore'); reload(s).splice(Math.min(i >>> 0, s.items.length), 0, own); adopt(own, s); save(s); return own; },
    replaceItem(item, i) { const s = of(this), own = check(item, 'replaceItem'), at = within(reload(s), i, 'replaceItem'); disown(s.items[at]); s.items[at] = own; adopt(own, s); save(s); return own; },
    removeItem(i) { const s = of(this), [old] = reload(s).splice(within(s.items, i, 'removeItem'), 1); disown(old); save(s); return old; },
    appendItem(item) { const s = of(this), own = check(item, 'appendItem'); reload(s).push(own); adopt(own, s); save(s); return own; },
    [Symbol.iterator]: Array.prototype[Symbol.iterator], ...more,
  });
  const index = (key) => (typeof key === 'string' && key !== '' && String(key >>> 0) === key ? key >>> 0 : -1);
  const traps = {
    get(o, key, self) { const i = index(key); return i < 0 ? Reflect.get(o, key, self) : reload(of(o))[i]; },
    has(o, key) { const i = index(key); return i < 0 ? Reflect.has(o, key) : i < reload(of(o)).length; },
    set(o, key, v, self) { const i = index(key); if (i < 0) return Reflect.set(o, key, v, self); self.replaceItem(v, i); return true; },
  };
  return (e, attribute, extra) => { const s = { e, name: attribute, text: null, items: [], ...extra }, inner = make(c, s), out = new Proxy(inner, traps); state.set(out, s); return out; };
};
const is = (c) => (item) => typeof item === 'object' && item !== null && state.has(item) && item instanceof c;
const transforms = listClass('SVGTransformList', { read: readTransforms, write: writeTransform, accepts: is(SVGTransform) }, {
  createSVGTransformFromMatrix(m) { const t = transform(); t.setMatrix(m); return t; },
  consolidate() { const s = of(this); if (!this.length) return null; const one = transform(1, s.items.reduce((all, t) => times(all, cellsOf(of(t).type, of(t).n)), IDENTITY)); return this.initialize(one); },
});
const points = listClass('SVGPointList', { read: (text) => { const n = faro.svgNumbers(text), out = []; for (let i = 0; i + 1 < n.length; i += 2) out.push(loose(SVGPoint, [n[i], n[i + 1]])); return out; }, write: (p) => `${show(p.x)} ${show(p.y)}`, accepts: is(SVGPoint) });
const numbers = listClass('SVGNumberList', { read: (text) => faro.svgNumbers(text).map((n) => loose(SVGNumber, [n])), write: (n) => show(n.value), accepts: is(SVGNumber) });
const lengths = listClass('SVGLengthList', { read: (text, s) => split(text).map(readLength).filter(Boolean).map((own) => { const l = looseLength(own, s.axis); of(l).e = s.e; return l; }), write: (l) => l.valueAsString, accepts: is(SVGLength) });
const strings = listClass('SVGStringList', { read: split, write: String, accepts: () => true });

// ---------------------------------------------------------------------- atributos

/** Una propiedad con su valor de base y el que tiene mientras se anima, que aquí es siempre el mismo. */
const pair = (name, get, set) => {
  const c = closed(name);
  Object.defineProperty(c.prototype, 'baseVal', { get() { return get(of(this)); }, set: set && function (v) { set(of(this), v); }, enumerable: true, configurable: true });
  Object.defineProperty(c.prototype, 'animVal', { get() { return get(of(this)); }, enumerable: true, configurable: true });
  return c;
};
const holder = (name) => pair(name, (s) => s.value);
const Animated = Object.fromEntries(['Length', 'LengthList', 'NumberList', 'TransformList', 'Rect', 'PreserveAspectRatio', 'Angle'].map((n) => [n, holder('SVGAnimated' + n)]));
const read = (s) => s.e.getAttribute(s.name);
const AnimatedNumber = pair('SVGAnimatedNumber', (s) => faro.svgNumbers(read(s) ?? '')[s.at] ?? (s.at ? faro.svgNumbers(read(s) ?? '')[0] : undefined) ?? s.other, (s, v) => s.e.setAttribute(s.name, show(finite(v, "set the 'baseVal' property on 'SVGAnimatedNumber'"))));
const AnimatedInteger = pair('SVGAnimatedInteger', (s) => Math.trunc(faro.svgNumbers(read(s) ?? '')[s.at] ?? s.other), (s, v) => s.e.setAttribute(s.name, Math.trunc(v) || 0));
const AnimatedBoolean = pair('SVGAnimatedBoolean', (s) => (read(s) === null ? s.other : read(s) === 'true'), (s, v) => s.e.setAttribute(s.name, !!v));
const AnimatedString = pair('SVGAnimatedString', (s) => read(s) ?? (s.name === 'href' ? s.e.getAttributeNS(XLINK, 'href') : null) ?? '', (s, v) => { if (s.name === 'href' && !s.e.hasAttribute('href') && s.e.hasAttributeNS(XLINK, 'href')) s.e.setAttributeNS(XLINK, 'xlink:href', v); else s.e.setAttribute(s.name, v); });
const AnimatedEnumeration = pair('SVGAnimatedEnumeration', (s) => { const own = read(s), i = s.values.indexOf(own); return i > 0 ? i : own === null || !s.odd ? s.other : s.odd; }, (s, v) => {
  if (!(v >= 1 && v < s.values.length)) throw new TypeError(`Failed to set the 'baseVal' property on 'SVGAnimatedEnumeration': The enumeration value provided is ${v >>> 0 ? `${v}, which is not settable` : '0, which is not settable'}.`);
  s.e.setAttribute(s.name, s.values[v]);
});

const ALIGN = ['', 'none', 'xMinYMin', 'xMidYMin', 'xMaxYMin', 'xMinYMid', 'xMidYMid', 'xMaxYMid', 'xMinYMax', 'xMidYMax', 'xMaxYMax'];
const fit = (s) => { const own = split(read(s) ?? ''), align = ALIGN.indexOf(own[0]); return align > 0 ? [align, own[1] === 'slice' ? 2 : 1] : [6, 1]; };
const setFit = (s, i, v, most) => { if (!(v >= 1 && v <= most)) fail('NotSupportedError', `Failed to set the '${i ? 'meetOrSlice' : 'align'}' property on 'SVGPreserveAspectRatio': Cannot set unknown ${i ? 'meetOrSlice' : 'alignment'}.`); const own = fit(s); own[i] = v; s.e.setAttribute(s.name, `${ALIGN[own[0]]} ${own[1] === 2 ? 'slice' : 'meet'}`); };
const SVGPreserveAspectRatio = closed('SVGPreserveAspectRatio', {
  get align() { return fit(of(this))[0]; }, set align(v) { setFit(of(this), 0, v, 10); }, get meetOrSlice() { return fit(of(this))[1]; }, set meetOrSlice(v) { setFit(of(this), 1, v, 2); },
}, { ...Object.fromEntries(['UNKNOWN', ...ALIGN.slice(1)].map((n, i) => ['SVG_PRESERVEASPECTRATIO_' + n.toUpperCase(), i])), SVG_MEETORSLICE_UNKNOWN: 0, SVG_MEETORSLICE_MEET: 1, SVG_MEETORSLICE_SLICE: 2 });

const own = (name, build) => ({ get() { return keep(this, name, build); } });
const simple = (c, attribute, more) => own(attribute + (more?.at ?? ''), (e) => make(c, { e, name: attribute, at: 0, other: 0, ...more }));
const length = (name, axis, other = '0') => own(name, (e) => make(Animated.Length, { value: make(SVGLength, { e, axis, read: () => readLength(e.getAttribute(name) ?? other) ?? readLength(other), write: ([type, n]) => e.setAttribute(name, show(n) + UNITS[type]) }) }));
const list = (kind, build, name, extra) => own(name, (e) => make(Animated[kind], { value: build(e, name, extra) }));
const string = (name) => simple(AnimatedString, name), number = (name, other = 0, at = 0) => simple(AnimatedNumber, name, { other, at }), choice = (name, values, other = 1, odd) => simple(AnimatedEnumeration, name, { values: ['', ...values], other, odd });
const viewBox = own('viewBox', (e) => make(Animated.Rect, { value: make(SVGRect, { read: () => { const n = faro.svgNumbers(e.getAttribute('viewBox') ?? ''); return n.length === 4 ? n : [0, 0, 0, 0]; }, write: (n) => e.setAttribute('viewBox', n.map(show).join(' ')) }) }));
const preserve = own('preserveAspectRatio', (e) => make(Animated.PreserveAspectRatio, { value: make(SVGPreserveAspectRatio, { e, name: 'preserveAspectRatio' }) }));
const transformed = (name) => list('TransformList', transforms, name);

const UNITS_TYPE = ['userSpaceOnUse', 'objectBoundingBox'];
expose(closed('SVGUnitTypes', {}, { SVG_UNIT_TYPE_UNKNOWN: 0, SVG_UNIT_TYPE_USERSPACEONUSE: 1, SVG_UNIT_TYPE_OBJECTBOUNDINGBOX: 2 }));
const at = (names, axis, other) => Object.fromEntries(names.map((n, i) => [n, length(n, Array.isArray(axis) ? axis[i] : axis, Array.isArray(other) ? other[i] : other)]));
const box = (...other) => at(['x', 'y', 'width', 'height'], ['x', 'y', 'x', 'y'], other.length ? other : '0');
const tests = { requiredExtensions: own('requiredExtensions', (e) => strings(e, 'requiredExtensions')), systemLanguage: own('systemLanguage', (e) => strings(e, 'systemLanguage')) };
const primitive = { ...box('0%', '0%', '100%', '100%'), result: string('result') };
const EDGES = ['duplicate', 'wrap', 'none'], CHANNELS = ['R', 'G', 'B', 'A'];
const MODES = 'normal multiply screen darken lighten overlay color-dodge color-burn hard-light soft-light difference exclusion hue saturation color luminosity'.split(' ');
const lit = { in1: string('in'), kernelUnitLengthX: number('kernelUnitLength'), kernelUnitLengthY: number('kernelUnitLength', 0, 1), surfaceScale: number('surfaceScale', 1) };
const MEMBERS = {
  Graphics: { transform: transformed('transform'), ...tests }, Geometry: { pathLength: number('pathLength') },
  SVG: { ...box('0', '0', '100%', '100%'), viewBox, preserveAspectRatio: preserve }, Symbol: { viewBox, preserveAspectRatio: preserve }, View: { viewBox, preserveAspectRatio: preserve },
  Rect: { ...box(), ...at(['rx', 'ry'], ['x', 'y']) }, Circle: at(['cx', 'cy', 'r'], ['x', 'y', 'r']), Ellipse: at(['cx', 'cy', 'rx', 'ry'], ['x', 'y', 'x', 'y']), Line: at(['x1', 'y1', 'x2', 'y2'], ['x', 'y', 'x', 'y']),
  Use: { ...box(), href: string('href') }, Image: { ...box(), href: string('href'), preserveAspectRatio: preserve }, ForeignObject: box(),
  A: { href: string('href'), target: string('target') }, Script: { href: string('href') }, MPath: { href: string('href') },
  TextContent: { textLength: length('textLength', 'x'), lengthAdjust: choice('lengthAdjust', ['spacing', 'spacingAndGlyphs']) },
  TextPositioning: { x: list('LengthList', lengths, 'x', { axis: 'x' }), y: list('LengthList', lengths, 'y', { axis: 'y' }), dx: list('LengthList', lengths, 'dx', { axis: 'x' }), dy: list('LengthList', lengths, 'dy', { axis: 'y' }), rotate: list('NumberList', numbers, 'rotate') },
  TextPath: { startOffset: length('startOffset', 'x'), method: choice('method', ['align', 'stretch']), spacing: choice('spacing', ['auto', 'exact'], 2), href: string('href') },
  Gradient: { gradientUnits: choice('gradientUnits', UNITS_TYPE, 2), gradientTransform: transformed('gradientTransform'), spreadMethod: choice('spreadMethod', ['pad', 'reflect', 'repeat']), href: string('href') },
  LinearGradient: at(['x1', 'y1', 'x2', 'y2'], ['x', 'y', 'x', 'y'], ['0%', '0%', '100%', '0%']), RadialGradient: at(['cx', 'cy', 'r', 'fx', 'fy', 'fr'], ['x', 'y', 'r', 'x', 'y', 'r'], ['50%', '50%', '50%', '50%', '50%', '0%']),
  Stop: { offset: own('offset', (e) => { const n = make(AnimatedNumber, { e, name: 'offset', at: 0, other: 0 }); return Object.defineProperty(n, 'baseVal', { get() { const text = e.getAttribute('offset') ?? '', [v = 0] = faro.svgNumbers(text); return text.trim().endsWith('%') ? v / 100 : v; }, set(v) { e.setAttribute('offset', show(v)); }, configurable: true }); }) },
  ClipPath: { clipPathUnits: choice('clipPathUnits', UNITS_TYPE), transform: transformed('transform') },
  Mask: { ...box('-10%', '-10%', '120%', '120%'), maskUnits: choice('maskUnits', UNITS_TYPE, 2), maskContentUnits: choice('maskContentUnits', UNITS_TYPE), ...tests },
  Pattern: { ...box(), patternUnits: choice('patternUnits', UNITS_TYPE, 2), patternContentUnits: choice('patternContentUnits', UNITS_TYPE), patternTransform: transformed('patternTransform'), viewBox, preserveAspectRatio: preserve, href: string('href'), ...tests },
  Marker: { ...at(['refX', 'refY', 'markerWidth', 'markerHeight'], ['x', 'y', 'x', 'y'], ['0', '0', '3', '3']), markerUnits: choice('markerUnits', UNITS_TYPE.slice(0, 1).concat('strokeWidth'), 2), viewBox, preserveAspectRatio: preserve,
    orientType: own('orientType', (e) => { const o = make(AnimatedEnumeration, { e, name: 'orient', values: ['', 'auto', '', '', 'auto-start-reverse'], other: 2, odd: 2 }); return o; }),
    orientAngle: own('orientAngle', (e) => make(Animated.Angle, { value: make(SVGAngle, { read: () => readAngle(e.getAttribute('orient') ?? '0') ?? [1, 0], write: ([type, n]) => e.setAttribute('orient', show(n) + ANGLES[type]) }) })) },
  Filter: { ...box('-10%', '-10%', '120%', '120%'), filterUnits: choice('filterUnits', UNITS_TYPE, 2), primitiveUnits: choice('primitiveUnits', UNITS_TYPE), href: string('href') },
  ComponentTransferFunction: { type: choice('type', ['identity', 'table', 'discrete', 'linear', 'gamma']), tableValues: list('NumberList', numbers, 'tableValues'), slope: number('slope', 1), intercept: number('intercept'), amplitude: number('amplitude', 1), exponent: number('exponent', 1), offset: number('offset') },
  FEBlend: { ...primitive, in1: string('in'), in2: string('in2'), mode: choice('mode', MODES) }, FEFlood: primitive, FEMerge: primitive, FETile: { ...primitive, in1: string('in') }, FEMergeNode: { in1: string('in') }, FEComponentTransfer: { ...primitive, in1: string('in') },
  FEColorMatrix: { ...primitive, in1: string('in'), type: choice('type', ['matrix', 'saturate', 'hueRotate', 'luminanceToAlpha']), values: list('NumberList', numbers, 'values') },
  FEComposite: { ...primitive, in1: string('in'), in2: string('in2'), operator: choice('operator', ['over', 'in', 'out', 'atop', 'xor', 'arithmetic', 'lighter']), k1: number('k1'), k2: number('k2'), k3: number('k3'), k4: number('k4') },
  FEConvolveMatrix: { ...primitive, in1: string('in'), orderX: simple(AnimatedInteger, 'order', { other: 3 }), orderY: simple(AnimatedInteger, 'order', { other: 3, at: 1 }), kernelMatrix: list('NumberList', numbers, 'kernelMatrix'), divisor: number('divisor', 1), bias: number('bias'), targetX: simple(AnimatedInteger, 'targetX', { other: 1 }), targetY: simple(AnimatedInteger, 'targetY', { other: 1 }), edgeMode: choice('edgeMode', EDGES), kernelUnitLengthX: number('kernelUnitLength'), kernelUnitLengthY: number('kernelUnitLength', 0, 1), preserveAlpha: simple(AnimatedBoolean, 'preserveAlpha', { other: false }) },
  FEDiffuseLighting: { ...primitive, ...lit, diffuseConstant: number('diffuseConstant', 1) }, FESpecularLighting: { ...primitive, ...lit, specularConstant: number('specularConstant', 1), specularExponent: number('specularExponent', 1) },
  FEDisplacementMap: { ...primitive, in1: string('in'), in2: string('in2'), scale: number('scale'), xChannelSelector: choice('xChannelSelector', CHANNELS, 4), yChannelSelector: choice('yChannelSelector', CHANNELS, 4) },
  FEDistantLight: { azimuth: number('azimuth'), elevation: number('elevation') }, FEPointLight: { x: number('x'), y: number('y'), z: number('z') },
  FESpotLight: Object.fromEntries(['x', 'y', 'z', 'pointsAtX', 'pointsAtY', 'pointsAtZ', 'specularExponent', 'limitingConeAngle'].map((n) => [n, number(n, n === 'specularExponent' ? 1 : 0)])),
  FEDropShadow: { ...primitive, in1: string('in'), dx: number('dx', 2), dy: number('dy', 2), stdDeviationX: number('stdDeviation', 2), stdDeviationY: number('stdDeviation', 2, 1) }, FEGaussianBlur: { ...primitive, in1: string('in'), stdDeviationX: number('stdDeviation'), stdDeviationY: number('stdDeviation', 0, 1) },
  FEImage: { ...primitive, href: string('href'), preserveAspectRatio: preserve }, FEMorphology: { ...primitive, in1: string('in'), operator: choice('operator', ['erode', 'dilate']), radiusX: number('radius'), radiusY: number('radius', 0, 1) }, FEOffset: { ...primitive, in1: string('in'), dx: number('dx'), dy: number('dy') },
  FETurbulence: { ...primitive, type: choice('type', ['fractalNoise', 'turbulence'], 2), baseFrequencyX: number('baseFrequency'), baseFrequencyY: number('baseFrequency', 0, 1), numOctaves: simple(AnimatedInteger, 'numOctaves', { other: 1 }), seed: number('seed'), stitchTiles: choice('stitchTiles', ['stitch', 'noStitch'], 2) },
};
for (const [name, members] of Object.entries(MEMBERS)) faro.properties(G[`SVG${name}Element`].prototype, members);
for (const c of [SVGPolygonElement, SVGPolylineElement]) faro.properties(c.prototype, { points: own('points', (e) => points(e, 'points')), animatedPoints: { get() { return this.points; } } });
faro.properties(SVGElement.prototype, { className: string('class') });
const { text } = faro.reflect;
faro.properties(SVGAElement.prototype, { download: text('download'), ping: text('ping'), rel: text('rel'), hreflang: text('hreflang'), type: text('type'), referrerPolicy: text('referrerpolicy'), relList: { get() { return faro.tokens(this, 'rel', 'noopener noreferrer opener'); }, set(v) { this.setAttribute('rel', v); } } });

const named = (prefix, list) => Object.fromEntries(['UNKNOWN', ...list].map((n, i) => [prefix + n, i]));
for (const [name, values] of Object.entries({
  Gradient: named('SVG_SPREADMETHOD_', ['PAD', 'REFLECT', 'REPEAT']), TextContent: named('LENGTHADJUST_', ['SPACING', 'SPACINGANDGLYPHS']), Marker: { ...named('SVG_MARKERUNITS_', ['USERSPACEONUSE', 'STROKEWIDTH']), ...named('SVG_MARKER_ORIENT_', ['AUTO', 'ANGLE']) },
  TextPath: { ...named('TEXTPATH_METHODTYPE_', ['ALIGN', 'STRETCH']), ...named('TEXTPATH_SPACINGTYPE_', ['AUTO', 'EXACT']) }, FEBlend: named('SVG_FEBLEND_MODE_', MODES.map((m) => m.toUpperCase().split('-').join('_'))),
  FEColorMatrix: named('SVG_FECOLORMATRIX_TYPE_', ['MATRIX', 'SATURATE', 'HUEROTATE', 'LUMINANCETOALPHA']), ComponentTransferFunction: named('SVG_FECOMPONENTTRANSFER_TYPE_', ['IDENTITY', 'TABLE', 'DISCRETE', 'LINEAR', 'GAMMA']),
  FEComposite: named('SVG_FECOMPOSITE_OPERATOR_', ['OVER', 'IN', 'OUT', 'ATOP', 'XOR', 'ARITHMETIC']), FEConvolveMatrix: named('SVG_EDGEMODE_', ['DUPLICATE', 'WRAP', 'NONE']), FEDisplacementMap: named('SVG_CHANNEL_', CHANNELS), FEMorphology: named('SVG_MORPHOLOGY_OPERATOR_', ['ERODE', 'DILATE']),
  FETurbulence: { ...named('SVG_TURBULENCE_TYPE_', ['FRACTALNOISE', 'TURBULENCE']), ...named('SVG_STITCHTYPE_', ['STITCH', 'NOSTITCH']) },
})) faro.constants(G[`SVG${name}Element`], values);

// ---------------------------------------------------------------------- medir y recorrer

const place = (e) => faro.svgPlace(e);
/** Sin nada dibujado, al menos las coordenadas de quien lo contiene. */
const around = (e, from) => { for (let n = e; n?.namespaceURI === NS; n = n.parentElement) { const p = place(n); if (p) return p.slice(from, from + 6); } return IDENTITY; };
mixin(SVGGraphicsElement.prototype, {
  getBBox() { const p = place(this); return loose(SVGRect, p ? p.slice(0, 4) : [0, 0, 0, 0]); },
  getCTM() { return matrix(around(this, 4)); }, getScreenCTM() { return matrix(around(this, 10)); },
  get nearestViewportElement() { return this.viewportElement; }, get farthestViewportElement() { let out = this.ownerSVGElement; while (out?.ownerSVGElement) out = out.ownerSVGElement; return out; },
});
const FIGURE = "on 'SVGGeometryElement'";
const measure = (e, what, method, x = 0, y = 0) => {
  if (e.localName !== 'path' && !e.isConnected) fail('InvalidStateError', `Failed to execute '${method}' ${FIGURE}: This element is non-rendered element.`);
  return faro.svgFigure(e, what, x, y);
};
mixin(SVGGeometryElement.prototype, {
  getTotalLength() { return measure(this, 'length', 'getTotalLength') ?? 0; },
  getPointAtLength(d) {
    const p = measure(this, 'point', 'getPointAtLength', finite(d, `execute 'getPointAtLength' ${FIGURE}`));
    if (!p) fail('InvalidStateError', `Failed to execute 'getPointAtLength' ${FIGURE}: The element's path is empty.`);
    return loose(SVGPoint, p);
  },
  isPointInFill(p = {}) { return !!measure(this, 'fill', 'isPointInFill', +(p.x ?? 0), +(p.y ?? 0)); }, isPointInStroke(p = {}) { return !!measure(this, 'stroke', 'isPointInStroke', +(p.x ?? 0), +(p.y ?? 0)); },
});
mixin(SVGSVGElement.prototype, {
  createSVGNumber() { return loose(SVGNumber, [0]); }, createSVGLength() { return looseLength(); }, createSVGAngle() { return looseAngle(); }, createSVGPoint() { return loose(SVGPoint, [0, 0]); }, createSVGMatrix() { return matrix(); }, createSVGRect() { return loose(SVGRect, [0, 0, 0, 0]); },
  createSVGTransform() { return transform(); }, createSVGTransformFromMatrix(m) { const t = transform(); t.setMatrix(m); return t; }, get currentScale() { return 1; }, set currentScale(v) {},
  get currentTranslate() { return keep(this, 'currentTranslate', () => loose(SVGPoint, [0, 0])); }, suspendRedraw() { return 1; }, unsuspendRedraw() {}, unsuspendRedrawAll() {}, forceRedraw() {}, pauseAnimations() {}, unpauseAnimations() {}, animationsPaused() { return false; }, getCurrentTime() { return faro.now() / 1000; }, setCurrentTime() {}, deselectAll() { G.getSelection().removeAllRanges(); },
  checkIntersection(e, r) { const p = place(e); return !!p && p[0] < r.x + r.width && r.x < p[0] + p[2] && p[1] < r.y + r.height && r.y < p[1] + p[3]; }, checkEnclosure(e, r) { const p = place(e); return !!p && p[0] >= r.x && p[1] >= r.y && p[0] + p[2] <= r.x + r.width && p[1] + p[3] <= r.y + r.height; },
  getIntersectionList(r, top) { return [...(top ?? this).querySelectorAll('*')].filter((e) => e instanceof SVGGeometryElement && this.checkIntersection(e, r)); }, getEnclosureList(r, top) { return [...(top ?? this).querySelectorAll('*')].filter((e) => e instanceof SVGGeometryElement && this.checkEnclosure(e, r)); },
});
for (const n of ['FEDropShadow', 'FEGaussianBlur']) mixin(G[`SVG${n}Element`].prototype, { setStdDeviation(x, y) { this.setAttribute('stdDeviation', `${show(x)} ${show(y)}`); } });
mixin(SVGMarkerElement.prototype, { setOrientToAuto() { this.setAttribute('orient', 'auto'); }, setOrientToAngle(a) { this.setAttribute('orient', a.valueAsString); } });
mixin(SVGTextContentElement.prototype, {
  getNumberOfChars() { return this.textContent.length; }, getComputedTextLength() { return place(this)?.[2] ?? 0; },
  getSubStringLength(from, count) { const all = this.getNumberOfChars(); if (from >= all) fail('IndexSizeError', `Failed to execute 'getSubStringLength' on 'SVGTextContentElement': The charnum provided (${from}) is greater than or equal to the maximum bound (${all}).`); return all ? this.getComputedTextLength() * Math.min(count, all - from) / all : 0; },
});
