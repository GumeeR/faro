// Lo que rodea a los lienzos: `<canvas>`, `ImageData`, `DOMMatrix` y `OffscreenCanvas`. El contexto 2D está en Rust.
const G = globalThis, { html, expose } = faro, Context2D = G.CanvasRenderingContext2D;

// ---------------------------------------------------------------------- DOMMatrix

const FLAT = ['m11', 'm12', 'm13', 'm14', 'm21', 'm22', 'm23', 'm24', 'm31', 'm32', 'm33', 'm34', 'm41', 'm42', 'm43', 'm44'];
const SHORT = { a: 0, b: 1, c: 4, d: 5, e: 12, f: 13 }, IDENTITY = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1], cells = new WeakMap();
const times = (a, b) => { const out = []; for (let c = 0; c < 4; c++) for (let r = 0; r < 4; r++) { let v = 0; for (let k = 0; k < 4; k++) v += a[k * 4 + r] * b[c * 4 + k]; out.push(v); } return out; };
const from2d = ([a, b, c, d, e, f]) => [a, b, 0, 0, c, d, 0, 0, 0, 0, 1, 0, e, f, 0, 1];
const matrixOf = (o) => { if (cells.has(o)) return cells.get(o); const m = [...IDENTITY]; FLAT.forEach((n, i) => { if (o?.[n] !== undefined) m[i] = +o[n]; }); for (const n in SHORT) if (o?.[n] !== undefined) m[SHORT[n]] = +o[n]; return m; };
class DOMMatrixReadOnly {
  constructor(init) {
    let m = IDENTITY;
    if (typeof init === 'string') m = init.trim() === 'none' || !init.trim() ? m : read(init); else if (init !== undefined) { const list = [...init].map(Number); if (list.length !== 6 && list.length !== 16) throw new TypeError(`Failed to construct '${this.constructor.name}': The sequence must contain 6 elements for a 2D matrix or 16 elements for a 3D matrix.`); m = list.length === 6 ? from2d(list) : list; }
    cells.set(this, [...m]);
  }
  static fromMatrix(o) { const m = new this(); cells.set(m, [...matrixOf(o)]); return m; }
  static fromFloat32Array(a) { return new this(a); } static fromFloat64Array(a) { return new this(a); }
  get is2D() { const m = cells.get(this); return [2, 3, 6, 7, 8, 9, 11, 14].every((i) => m[i] === 0) && m[10] === 1 && m[15] === 1; }
  get isIdentity() { return cells.get(this).every((v, i) => v === IDENTITY[i]); }
  multiply(o) { return make(times(cells.get(this), matrixOf(o))); } translate(x = 0, y = 0, z = 0) { return make(times(cells.get(this), [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, x, y, z, 1])); }
  scale(x = 1, y = x, z = 1, ox = 0, oy = 0, oz = 0) { return make(times(times(times(cells.get(this), [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, ox, oy, oz, 1]), [x, 0, 0, 0, 0, y, 0, 0, 0, 0, z, 0, 0, 0, 0, 1]), [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, -ox, -oy, -oz, 1])); }
  rotate(x = 0, y, z) {
    if (y === undefined && z === undefined) { z = x; x = 0; y = 0; }
    const m = (angle, at) => { const s = Math.sin((angle * Math.PI) / 180), c = Math.cos((angle * Math.PI) / 180), out = [...IDENTITY], [i, j] = at; out[i * 5] = c; out[j * 5] = c; out[i * 4 + j] = s; out[j * 4 + i] = -s; return out; };
    return make(times(times(times(cells.get(this), m(z || 0, [0, 1])), m(-(y || 0), [0, 2])), m(x || 0, [1, 2])));
  }
  rotateFromVector(x = 0, y = 0) { return this.rotate((Math.atan2(y, x) * 180) / Math.PI); } skewX(v = 0) { return make(times(cells.get(this), from2d([1, 0, Math.tan((v * Math.PI) / 180), 1, 0, 0]))); } skewY(v = 0) { return make(times(cells.get(this), from2d([1, Math.tan((v * Math.PI) / 180), 0, 1, 0, 0]))); }
  flipX() { return this.scale(-1, 1); } flipY() { return this.scale(1, -1); }
  inverse() {
    // Gauss-Jordan con la matriz por columnas.
    const m = cells.get(this), a = [0, 1, 2, 3].map((r) => [0, 1, 2, 3].map((c) => m[c * 4 + r]).concat([0, 1, 2, 3].map((c) => +(c === r))));
    for (let c = 0; c < 4; c++) { let p = c; for (let r = c; r < 4; r++) if (Math.abs(a[r][c]) > Math.abs(a[p][c])) p = r; if (!a[p][c]) return make(Array(16).fill(NaN)); [a[c], a[p]] = [a[p], a[c]]; const k = a[c][c]; a[c] = a[c].map((v) => v / k); for (let r = 0; r < 4; r++) if (r !== c) { const q = a[r][c]; if (q) a[r] = a[r].map((v, i) => v - q * a[c][i]); } }
    const out = []; for (let c = 0; c < 4; c++) for (let r = 0; r < 4; r++) out.push(a[r][4 + c]); return make(out);
  }
  transformPoint(p = {}) { const m = cells.get(this), v = [p.x ?? 0, p.y ?? 0, p.z ?? 0, p.w ?? 1], at = (r) => m[r] * v[0] + m[4 + r] * v[1] + m[8 + r] * v[2] + m[12 + r] * v[3]; return new DOMPoint(at(0), at(1), at(2), at(3)); }
  toFloat64Array() { return new Float64Array(cells.get(this)); } toFloat32Array() { return new Float32Array(cells.get(this)); }
  toString() { const m = cells.get(this); return this.is2D ? `matrix(${Object.values(SHORT).map((i) => m[i]).join(', ')})` : `matrix3d(${m.join(', ')})`; }
  toJSON() { const out = {}; for (const n of [...Object.keys(SHORT), ...FLAT]) out[n] = this[n]; return { ...out, is2D: this.is2D, isIdentity: this.isIdentity }; }
}
const read = (css) => {
  // `matrix(…)` y `matrix3d(…)` se leen aquí; las demás funciones las resuelve el estilo de un elemento suelto.
  const at = css.indexOf('('), name = css.slice(0, at).trim(), list = css.slice(at + 1, css.lastIndexOf(')')).split(',').map(Number);
  if (name === 'matrix' && list.length === 6) return from2d(list);
  if (name === 'matrix3d' && list.length === 16) return list;
  return faro.fail('SyntaxError', `Failed to construct 'DOMMatrix': Failed to parse '${css}'.`);
};
class DOMMatrix extends DOMMatrixReadOnly {
  #set(m) { cells.set(this, cells.get(m)); return this; }
  multiplySelf(o) { return this.#set(this.multiply(o)); } preMultiplySelf(o) { cells.set(this, times(matrixOf(o), cells.get(this))); return this; } translateSelf(...a) { return this.#set(this.translate(...a)); } scaleSelf(...a) { return this.#set(this.scale(...a)); } rotateSelf(...a) { return this.#set(this.rotate(...a)); } skewXSelf(v) { return this.#set(this.skewX(v)); } skewYSelf(v) { return this.#set(this.skewY(v)); } invertSelf() { return this.#set(this.inverse()); } setMatrixValue(s) { cells.set(this, read(s)); return this; }
}
const make = (m) => { const out = new DOMMatrix(); cells.set(out, m); return out; };
[...FLAT.map((n, i) => [n, i]), ...Object.entries(SHORT)].forEach(([n, i]) => {
  Object.defineProperty(DOMMatrixReadOnly.prototype, n, { get() { return cells.get(this)[i]; }, enumerable: true, configurable: true });
  Object.defineProperty(DOMMatrix.prototype, n, { get() { return cells.get(this)[i]; }, set(v) { cells.get(this)[i] = +v; }, enumerable: true, configurable: true });
});
expose(DOMMatrixReadOnly, DOMMatrix);
G.WebKitCSSMatrix = DOMMatrix;

// ---------------------------------------------------------------------- contexto: lo que no hace falta que sea rápido

const measure = Context2D.prototype._measure, matrix = Context2D.prototype._matrix;
delete Context2D.prototype._measure; delete Context2D.prototype._matrix;
const FIELDS = ['width', 'actualBoundingBoxLeft', 'actualBoundingBoxRight', 'actualBoundingBoxAscent', 'actualBoundingBoxDescent', 'fontBoundingBoxAscent', 'fontBoundingBoxDescent', 'emHeightAscent', 'emHeightDescent'];
class TextMetrics { #list; constructor(list) { this.#list = list; } static { FIELDS.forEach((n, i) => Object.defineProperty(this.prototype, n, { get() { return this.#list[i]; }, enumerable: true, configurable: true })); } }
class ImageData {
  #width; #height; #data;
  constructor(a, b, c) {
    if (typeof a === 'object' && a) {
      if (a.length % 4) faro.fail('InvalidStateError', "Failed to construct 'ImageData': The input data length is not a multiple of 4.");
      const h = a.length / 4 / b;
      if (!Number.isInteger(h) || (c !== undefined && c !== h)) faro.fail('IndexSizeError', "Failed to construct 'ImageData': The input data length is not a multiple of (4 * width).");
      this.#data = a; this.#width = b; this.#height = h;
    } else {
      this.#width = a >>> 0; this.#height = b >>> 0;
      if (!this.#width || !this.#height) faro.fail('IndexSizeError', `Failed to construct 'ImageData': The source ${this.#width ? 'height' : 'width'} is zero or not a number.`);
      this.#data = new Uint8ClampedArray(this.#width * this.#height * 4);
    }
  }
  get width() { return this.#width; } get height() { return this.#height; } get data() { return this.#data; } get colorSpace() { return 'srgb'; }
}
expose(TextMetrics, ImageData);
const owners = new WeakMap(), node = (c) => { const e = owners.get(c); return e instanceof OffscreenCanvas ? inner.get(e) : e; };
faro.mixin(Context2D.prototype, {
  get canvas() { return owners.get(this); },
  measureText(s) { return new TextMetrics(measure.call(this, String(s))); }, getTransform() { return new DOMMatrix(matrix.call(this)); },
  createImageData(w, h) { return typeof w === 'object' ? new ImageData(w.width, w.height) : new ImageData(Math.abs(w), Math.abs(h)); },
  getImageData(x, y, w, h) {
    x = Math.trunc(x); y = Math.trunc(y); w = Math.trunc(w); h = Math.trunc(h);
    if (!w || !h) faro.fail('IndexSizeError', `Failed to execute 'getImageData' on 'CanvasRenderingContext2D': The source ${w ? 'height' : 'width'} is 0.`);
    if (w < 0) { x += w; w = -w; } if (h < 0) { y += h; h = -h; }
    return new ImageData(faro.canvasRead(node(this), x, y, w, h), w, h);
  },
  putImageData(image, x, y, dx = 0, dy = 0, dw = image.width, dh = image.height) {
    if (!(image instanceof ImageData)) throw new TypeError("Failed to execute 'putImageData' on 'CanvasRenderingContext2D': parameter 1 is not of type 'ImageData'.");
    if (dw < 0) { dx += dw; dw = -dw; } if (dh < 0) { dy += dh; dh = -dh; }
    faro.canvasWrite(node(this), image.data, image.width, image.height, Math.trunc(x), Math.trunc(y), dx, dy, dw, dh);
  },
  getContextAttributes() { return { alpha: true, colorSpace: 'srgb', desynchronized: false, willReadFrequently: false }; }, scrollPathIntoView() {},
});
const raw = { drawImage: Context2D.prototype.drawImage, createPattern: Context2D.prototype.createPattern };
for (const n in raw) faro.mixin(Context2D.prototype, { [n](image, ...rest) { return raw[n].call(this, inner.get(image) ?? image, ...rest); } });
const inner = new WeakMap(), contexts = new WeakMap(), kinds = new WeakMap();
const context = (e, owner, kind) => {
  if (kind !== '2d') return null;
  if (!contexts.has(e)) { const c = faro.canvas2d(e); owners.set(c, owner); contexts.set(e, c); }
  return contexts.get(e);
};
const side = (name, other) => ({ get() { const n = parseInt(this.getAttribute(name), 10); return n >= 0 ? n : other; }, set(v) { this.setAttribute(name, Math.trunc(v) >>> 0); } });
const toBlob = (e, type) => { const png = faro.canvasPng(e); if (png === null) return null; return new Blob([faro.toArray(png)], { type: 'image/png' }); };
html('HTMLCanvasElement', { width: side('width', 300), height: side('height', 150) }, HTMLElement, {
  getContext(kind) { return context(this, this, String(kind)); },
  toDataURL() { const png = faro.canvasPng(this); return png === null ? 'data:,' : 'data:image/png;base64,' + faro.btoa(png); },
  toBlob(f, type) { const b = toBlob(this, type); faro.queueTask(() => f(b)); }, captureStream() { return faro.fail('NotSupportedError', 'No disponible'); },
});
// En un `Worker` no hay `document` a la vista, pero sí uno vacío por debajo.
const page = G.document, newCanvas = () => page.createElement('canvas');
class OffscreenCanvas extends EventTarget {
  constructor(w, h) { super(); const e = newCanvas(); e.width = w; e.height = h; inner.set(this, e); }
  get width() { return inner.get(this).width; } set width(v) { inner.get(this).width = v; } get height() { return inner.get(this).height; } set height(v) { inner.get(this).height = v; }
  getContext(kind) { return context(inner.get(this), this, String(kind)); } convertToBlob(o) { return Promise.resolve(toBlob(inner.get(this), o?.type)); }
  transferToImageBitmap() { const b = bitmap(inner.get(this), 0, 0, this.width, this.height); inner.get(this).width = this.width; return b; }
}
class ImageBitmap { get width() { return inner.get(this)?.width ?? 0; } get height() { return inner.get(this)?.height ?? 0; } close() { inner.delete(this); } }
const bitmap = (source, x, y, w, h, o = {}) => {
  const e = newCanvas(), b = new ImageBitmap(); e.width = o.resizeWidth ?? Math.abs(w); e.height = o.resizeHeight ?? Math.abs(h);
  const c = e.getContext('2d');
  if (source instanceof ImageData) { const t = newCanvas(); t.width = source.width; t.height = source.height; t.getContext('2d').putImageData(source, 0, 0); source = t; }
  if (o.imageOrientation === 'flipY') { c.translate(0, e.height); c.scale(1, -1); }
  c.drawImage(source, x, y, w, h, 0, 0, e.width, e.height); inner.set(b, e); return b;
};
expose(OffscreenCanvas, ImageBitmap);
G.createImageBitmap = async function createImageBitmap(source, ...rest) {
  let url;
  if (source instanceof Blob) { url = URL.createObjectURL(source); source = Object.assign(new Image(), { src: url }); try { await source.decode(); } finally { URL.revokeObjectURL(url); } }
  const o = typeof rest.at(-1) === 'object' ? rest.pop() : {}, w = source.naturalWidth ?? source.width, h = source.naturalHeight ?? source.height, [x, y, cw, ch] = rest.length ? rest : [0, 0, w, h];
  if (!cw || !ch) throw new DOMException('The source image could not be decoded.', 'InvalidStateError');
  return bitmap(source, x, y, cw, ch, o);
};
