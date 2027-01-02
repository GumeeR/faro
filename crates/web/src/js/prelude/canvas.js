// Lo que rodea a los lienzos: `<canvas>`, `ImageData`, `DOMMatrix` y `OffscreenCanvas`. El contexto 2D está en Rust.
const G = globalThis, { html, expose } = faro, Context2D = G.CanvasRenderingContext2D;

// ---------------------------------------------------------------------- DOMMatrix

const FLAT = ['m11', 'm12', 'm13', 'm14', 'm21', 'm22', 'm23', 'm24', 'm31', 'm32', 'm33', 'm34', 'm41', 'm42', 'm43', 'm44'];
const SHORT = { a: 0, b: 1, c: 4, d: 5, e: 12, f: 13 }, IDENTITY = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1], cells = faro.inside('DOMMatrix DOMMatrixReadOnly', 'DOMMatrixReadOnly');
const times = (a, b) => { const out = []; for (let c = 0; c < 4; c++) for (let r = 0; r < 4; r++) { let v = 0; for (let k = 0; k < 4; k++) v += a[k * 4 + r] * b[c * 4 + k]; out.push(v); } return out; };
const from2d = ([a, b, c, d, e, f]) => [a, b, 0, 0, c, d, 0, 0, 0, 0, 1, 0, e, f, 0, 1];
/** Un diccionario no puede decir dos cosas distintas de lo mismo. */
const coherent = (o) => {
  for (const n in SHORT) if (o?.[n] !== undefined && o[FLAT[SHORT[n]]] !== undefined && +o[n] !== +o[FLAT[SHORT[n]]]) return false;
  return !o?.is2D || FLAT.every((n, i) => [0, 1, 4, 5, 12, 13].includes(i) || o[n] === undefined || +o[n] === IDENTITY[i]);
};
const matrixOf = (o) => { if (cells.has(o)) return cells.get(o); if (!coherent(o)) throw new TypeError("Failed to read the matrix: The members of the dictionary contradict each other."); const m = [...IDENTITY]; FLAT.forEach((n, i) => { if (o?.[n] !== undefined) m[i] = +o[n]; }); for (const n in SHORT) if (o?.[n] !== undefined) m[SHORT[n]] = +o[n]; return m; };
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
  rotateAxisAngle(x = 0, y = 0, z = 0, angle = 0) {
    const long = Math.hypot(x, y, z);
    if (!long || !angle) return make([...cells.get(this)]);
    // Alrededor del eje de la pantalla sale exacto, y sigue siendo plana.
    if (!x && !y) return this.rotate(angle * Math.sign(z));
    const [a, b, c] = [x / long, y / long, z / long], s = Math.sin((angle * Math.PI) / 180), k = Math.cos((angle * Math.PI) / 180), t = 1 - k;
    return make(times(cells.get(this), [t * a * a + k, t * a * b + s * c, t * a * c - s * b, 0, t * a * b - s * c, t * b * b + k, t * b * c + s * a, 0, t * a * c + s * b, t * b * c - s * a, t * c * c + k, 0, 0, 0, 0, 1]));
  }
  scale3d(s = 1, ox = 0, oy = 0, oz = 0) { return this.scale(s, s, s, ox, oy, oz); } scaleNonUniform(x = 1, y = 1) { return this.scale(x, y, 1); }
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
  multiplySelf(o) { return this.#set(this.multiply(o)); } preMultiplySelf(o) { cells.set(this, times(matrixOf(o), cells.get(this))); return this; } translateSelf(...a) { return this.#set(this.translate(...a)); } scaleSelf(...a) { return this.#set(this.scale(...a)); } rotateSelf(...a) { return this.#set(this.rotate(...a)); } rotateFromVectorSelf(...a) { return this.#set(this.rotateFromVector(...a)); } rotateAxisAngleSelf(...a) { return this.#set(this.rotateAxisAngle(...a)); } scale3dSelf(...a) { return this.#set(this.scale3d(...a)); } skewXSelf(v) { return this.#set(this.skewX(v)); } skewYSelf(v) { return this.#set(this.skewY(v)); } invertSelf() { return this.#set(this.inverse()); } setMatrixValue(s) { cells.set(this, read(s)); return this; }
}
const make = (m) => { const out = new DOMMatrix(); cells.set(out, m); return out; };
[...FLAT.map((n, i) => [n, i]), ...Object.entries(SHORT)].forEach(([n, i]) => {
  Object.defineProperty(DOMMatrixReadOnly.prototype, n, { get() { return cells.get(this)[i]; }, enumerable: true, configurable: true });
  Object.defineProperty(DOMMatrix.prototype, n, { get() { return cells.get(this)[i]; }, set(v) { cells.get(this)[i] = +v; }, enumerable: true, configurable: true });
});
expose(DOMMatrixReadOnly, DOMMatrix);
faro.mixin(G.DOMPointReadOnly.prototype, { matrixTransform(matrix) { return DOMMatrixReadOnly.fromMatrix(matrix).transformPoint(this); } });
faro.shapes.DOMMatrix = DOMMatrix.prototype; faro.shapes.DOMMatrixReadOnly = DOMMatrixReadOnly.prototype;
G.WebKitCSSMatrix = DOMMatrix;

// ---------------------------------------------------------------------- contexto: lo que no hace falta que sea rápido

const FIELDS = ['width', 'actualBoundingBoxLeft', 'actualBoundingBoxRight', 'actualBoundingBoxAscent', 'actualBoundingBoxDescent', 'fontBoundingBoxAscent', 'fontBoundingBoxDescent', 'emHeightAscent', 'emHeightDescent', 'hangingBaseline', 'alphabeticBaseline', 'ideographicBaseline'];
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
  static { faro.isPixels = (o) => typeof o === 'object' && o !== null && #data in o; }
}
expose(TextMetrics, ImageData);
faro.hook('imageData', (data, w, h) => new ImageData(data, w, h));
// Un lienzo guarda su contexto y si le ha dado el mando a un `OffscreenCanvas`; este, el elemento que lleva dentro, su contexto y el puerto por el que manda
// lo que se dibuja; y un `ImageBitmap`, un elemento. Está en los propios objetos: valen también los de otro marco.
const ofPage = 'HTMLCanvasElement', ofNobody = 'OffscreenCanvas', innerOf = (o, name) => faro.need(o, name);
const stateOf = (e) => { if (faro.peek(e, ofPage) === undefined) { faro.needCanvas(e); faro.extend(e, ofPage, [null, false]); } return e; };
faro.mixin(Context2D.prototype, {
  measureText(s) { return new TextMetrics(faro.measureText(this, String(s))); }, getTransform() { return make(from2d(faro.contextMatrix(this))); },
  createImageData(w, h) { faro.needContext(this); return typeof w === 'object' ? new ImageData(w.width, w.height) : new ImageData(Math.abs(w), Math.abs(h)); },
  getImageData(x, y, w, h) {
    faro.needContext(this);
    x = Math.trunc(x); y = Math.trunc(y); w = Math.trunc(w); h = Math.trunc(h);
    if (!w || !h) faro.fail('IndexSizeError', `Failed to execute 'getImageData' on 'CanvasRenderingContext2D': The source ${w ? 'height' : 'width'} is 0.`);
    if (w < 0) { x += w; w = -w; } if (h < 0) { y += h; h = -h; }
    return faro.canvasRead(this, x, y, w, h);
  },
  putImageData(image, x, y, dx = 0, dy = 0, dw = image.width, dh = image.height) {
    faro.needContext(this);
    if (!faro.isPixels(image)) throw new TypeError("Failed to execute 'putImageData' on 'CanvasRenderingContext2D': parameter 1 is not of type 'ImageData'.");
    if (dw < 0) { dx += dw; dw = -dw; } if (dh < 0) { dy += dh; dh = -dh; }
    faro.canvasWrite(this, image.data, image.width, image.height, Math.trunc(x), Math.trunc(y), dx, dy, dw, dh);
  },
  getContextAttributes() { return { alpha: true, colorSpace: 'srgb', desynchronized: false, willReadFrequently: false }; }, scrollPathIntoView() {},
});
const side = (name, other) => ({
  get() { faro.needCanvas(this); const n = parseInt(this.getAttribute(name), 10); return n >= 0 ? n : other; },
  set(v) {
    faro.needCanvas(this);
    if (faro.peek(this, ofPage, 1)) faro.fail('InvalidStateError', `Failed to set the '${name}' property on 'HTMLCanvasElement': Cannot resize canvas after call to transferControlToOffscreen().`);
    this.setAttribute(name, Math.trunc(v) >>> 0);
  },
});
const toBlob = (e) => { const png = faro.canvasPng(e); if (png === null) return null; return new Blob([faro.toArray(png)], { type: 'image/png' }); };
html('HTMLCanvasElement', { width: side('width', 300), height: side('height', 150) }, HTMLElement, {
  getContext(kind) {
    const e = stateOf(this);
    if (faro.peek(e, ofPage, 1)) faro.fail('InvalidStateError', "Failed to execute 'getContext' on 'HTMLCanvasElement': Cannot get context from a canvas that has transferred its control to offscreen.");
    if (String(kind) !== '2d') return null;
    return faro.peek(e, ofPage) ?? (faro.change(e, ofPage, 0, faro.canvas2d(e, e)), faro.peek(e, ofPage));
  },
  toDataURL() { const png = faro.canvasPng(this); return png === null ? 'data:,' : 'data:image/png;base64,' + faro.btoa(png); },
  toBlob(f, type) { const b = toBlob(this); faro.queueTask(() => f(b)); }, captureStream() { return faro.fail('NotSupportedError', 'No disponible'); },
  transferControlToOffscreen() {
    const e = stateOf(this), what = "Failed to execute 'transferControlToOffscreen' on 'HTMLCanvasElement': Cannot transfer control from a canvas ";
    if (faro.peek(e, ofPage, 1)) faro.fail('InvalidStateError', `${what}for more than one time.`);
    if (faro.peek(e, ofPage)) faro.fail('InvalidStateError', `${what}that has a rendering context.`);
    const out = new OffscreenCanvas(e.width, e.height), ports = faro.newPorts(), page = new WeakRef(e);
    faro.change(e, ofPage, 1, true); faro.change(out, ofNobody, 2, ports[0]);
    // Los píxeles son del contexto: este no se le da a nadie.
    faro.listen(ports[1], (list) => {
      const e = page.deref();
      if (!e) { faro.stopListening(ports[1]); return; }
      if (!faro.peek(e, ofPage)) faro.change(e, ofPage, 0, faro.canvas2d(e, e));
      faro.showPixels(faro.peek(e, ofPage), list[0], list[1], list[2]);
    });
    return out;
  },
});
// En un `Worker` no hay `document` a la vista, pero sí uno vacío por debajo.
const page = G.document, newCanvas = () => page.createElement('canvas');
/** Lo que se ha dibujado en uno que manda en el de una página, cuando acaba la tarea que lo ha dibujado. */
const commit = (o) => { const port = faro.peek(o, ofNobody, 2), c = faro.peek(o, ofNobody, 1); if (port && c) faro.postToPort(port, faro.contextPixels(c)); };
faro.hook('canvasDrawn', commit);
class OffscreenCanvas extends EventTarget {
  constructor(w, h) {
    if (arguments.length < 2) throw new TypeError(`Failed to construct 'OffscreenCanvas': 2 arguments required, but only ${arguments.length} present.`);
    super(); const e = newCanvas(); e.width = w; e.height = h; faro.extend(this, ofNobody, [e, null, 0]);
  }
  get width() { return innerOf(this, ofNobody)?.width ?? 0; } set width(v) { const e = innerOf(this, ofNobody); if (e) { e.width = v; commit(this); } }
  get height() { return innerOf(this, ofNobody)?.height ?? 0; } set height(v) { const e = innerOf(this, ofNobody); if (e) { e.height = v; commit(this); } }
  getContext(kind) {
    const e = innerOf(this, ofNobody);
    if (!e) faro.fail('InvalidStateError', "Failed to execute 'getContext' on 'OffscreenCanvas': OffscreenCanvas object is detached");
    if (String(kind) !== '2d') return null;
    if (!faro.peek(this, ofNobody, 1)) { const c = faro.canvas2d(e, this); faro.change(this, ofNobody, 1, c); if (faro.peek(this, ofNobody, 2)) faro.linkContext(c); }
    return faro.peek(this, ofNobody, 1);
  }
  convertToBlob() { return Promise.resolve(toBlob(innerOf(this, ofNobody))); }
  transferToImageBitmap() {
    const e = innerOf(this, ofNobody);
    if (!e) faro.fail('InvalidStateError', "Failed to execute 'transferToImageBitmap' on 'OffscreenCanvas': Cannot transfer an ImageBitmap from a detached OffscreenCanvas");
    const b = bitmap(e, 0, 0, e.width, e.height); e.width = e.width; return b;
  }
}
class ImageBitmap {
  constructor(key) { if (key !== made) throw new TypeError("Failed to construct 'ImageBitmap': Illegal constructor"); }
  get width() { return innerOf(this, 'ImageBitmap')?.width ?? 0; } get height() { return innerOf(this, 'ImageBitmap')?.height ?? 0; } close() { faro.change(this, 'ImageBitmap', 0, null); }
}
const made = Symbol('mapa'), newBitmap = (e) => { const b = new ImageBitmap(made); faro.store(b, 'ImageBitmap', e); return b; };
const bitmap = (source, x, y, w, h, o = {}) => {
  const e = newCanvas(); e.width = o.resizeWidth ?? Math.abs(w); e.height = o.resizeHeight ?? Math.abs(h);
  const c = e.getContext('2d');
  if (faro.isPixels(source)) source = faro.peek(fromPixels(source.width, source.height, source.data), 'ImageBitmap');
  if (o.imageOrientation === 'flipY') { c.translate(0, e.height); c.scale(1, -1); }
  c.drawImage(source, x, y, w, h, 0, 0, e.width, e.height); return newBitmap(e);
};
/** Un `ImageBitmap` con esos píxeles, y los de uno. */
const fromPixels = (w, h, data) => { const e = newCanvas(); e.width = w; e.height = h; faro.canvasWrite(e.getContext('2d'), data, w, h, 0, 0, 0, 0, w, h); return newBitmap(e); };
faro.newBitmap = (w, h, bytes) => { const e = newCanvas(); e.width = w; e.height = h; faro.showPixels(e.getContext('2d'), w, h, bytes); return newBitmap(e); };
faro.bitmapPixels = (b) => faro.contextPixels(innerOf(b, 'ImageBitmap').getContext('2d'));
faro.newOffscreen = (w, h, port) => { const o = new OffscreenCanvas(w, h); faro.change(o, ofNobody, 2, port); return o; };
expose(OffscreenCanvas, ImageBitmap);
G.createImageBitmap = async function createImageBitmap(source, ...rest) {
  let url;
  if (faro.blobData(source)) { url = URL.createObjectURL(source); source = Object.assign(new Image(), { src: url }); try { await source.decode(); } catch { throw new DOMException('The source image could not be decoded.', 'InvalidStateError'); } finally { URL.revokeObjectURL(url); } }
  const o = typeof rest.at(-1) === 'object' ? rest.pop() : {}, w = source.naturalWidth ?? source.width, h = source.naturalHeight ?? source.height, [x, y, cw, ch] = rest.length ? rest : [0, 0, w, h];
  if (!cw || !ch) throw new DOMException('The source image could not be decoded.', 'InvalidStateError');
  return bitmap(source, x, y, cw, ch, o);
};
