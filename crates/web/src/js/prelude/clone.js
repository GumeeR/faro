// Copias: `structuredClone`, los mensajes y lo que los lleva de un sitio a otro. Una copia es una lista seguida de valores sencillos, que es lo único
// que puede salir de un montón de JavaScript y entrar en otro.
const G = globalThis, { expose, fire } = faro;
const PLAIN = 0, BIGINT = 1, SEEN = 2, ARRAY = 3, OBJECT = 4, DATE = 5, REGEXP = 6, MAP = 7, SET = 8, ERROR = 9, BUFFER = 10, VIEW = 11, BOXED = 12, BLOB = 13, PORT = 14, PIXELS = 15, KEY = 16, SHAPE = 17, EXCEPTION = 18, BITMAP = 19, OFFSCREEN = 20, READABLE = 21, WRITABLE = 22, TRANSFORM = 23, FILES = 24;
// Lo que se va en vez de copiarse, y cómo lo llaman los errores.
const MOVABLE = { [BUFFER]: 'ArrayBuffer', [PORT]: 'MessagePort', [BITMAP]: 'ImageBitmap', [OFFSCREEN]: 'OffscreenCanvas', [READABLE]: 'ReadableStream', [WRITABLE]: 'WritableStream', [TRANSFORM]: 'TransformStream' };
const ERRORS = { Error, EvalError, RangeError, ReferenceError, SyntaxError, TypeError, URIError };
const VIEWS = Object.fromEntries([Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, BigInt64Array, BigUint64Array, Float32Array, Float64Array, G.Float16Array, DataView].filter(Boolean).map((C) => [C.name, C]));

// De qué clase es un objeto lo dice lo que lleva dentro, no su prototipo: puede venir de otro documento, o tenerlo cambiado.
const { classOf } = faro, { call } = Function.prototype, method = (C, name) => call.bind(C.prototype[name]), getter = (C, name) => call.bind(Object.getOwnPropertyDescriptor(C.prototype, name).get);
const { Map: PageMap, Set: PageSet } = faro.real, timeOf = method(Date, 'getTime'), eachOf = method(PageMap, 'forEach'), eachIn = method(PageSet, 'forEach'), putOf = method(PageMap, 'set'), addTo = method(PageSet, 'add'), detach = method(ArrayBuffer, 'transfer'), isDetached = getter(ArrayBuffer, 'detached'), sourceOf = getter(RegExp, 'source'), flagsOf = getter(RegExp, 'flags');
const viewName = getter(Object.getPrototypeOf(Uint8Array), Symbol.toStringTag), isBuffer = (x) => classOf(x) === 'ArrayBuffer';
/** Lo que es solo unas medidas. Los demás objetos del navegador no se copian, menos los que se nombran abajo. */
const { shapes } = faro;
const show = (x) => (typeof x === 'symbol' || typeof x === 'function' ? String(x) : '#<' + (x?.constructor?.name ?? 'Object') + '>');

const S = faro.streams, { getPrototypeOf } = Object;
/** Qué se puede llevar de un sitio a otro, o nada. */
const movable = (x) => {
  if (typeof x !== 'object') return 0;
  if (isBuffer(x)) return BUFFER;
  for (const kind of [PORT, BITMAP, OFFSCREEN]) if (faro.peek(x, MOVABLE[kind]) !== undefined) return kind;
  return S.streamOf(x) ? READABLE : S.writableOf(x) ? WRITABLE : S.transformOf(x) ? TRANSFORM : 0;
};
const isLocked = (x, kind) => (kind === READABLE ? S.streamOf(x).reader : kind === WRITABLE ? S.writableOf(x).writer : S.transformOf(x).readable.reader ?? S.transformOf(x).writable.writer) !== null;

/** Convierte un valor en una lista. `what` es quien lo pide, para los errores, y `transfer`, lo que se va en vez de copiarse. */
faro.pack = (value, what, transfer = []) => {
  const out = new List(), seen = new Map(), moved = new Map(), gone = new List();
  const fail = (text, name = 'DataCloneError') => faro.fail(name, what ? `Failed to execute ${what}: ${text}` : text);
  for (let i = 0; i < transfer.length; i++) {
    const x = transfer[i], kind = movable(x), name = MOVABLE[kind];
    if (!kind) fail(`Value at index ${i} does not have a transferable type.`);
    if (moved.has(x)) fail(`${kind === PORT ? 'Message port' : name} at index ${i} is a duplicate of an earlier ${kind === PORT ? 'port' : name}.`);
    if (kind === BUFFER) { if (isDetached(x)) fail(`ArrayBuffer at index ${i} is already detached.`); } else if (kind === PORT) { if (!idOf(x)) fail(`Port at index ${i} is already neutered.`); } else if (kind === BITMAP) { if (!faro.peek(x, name)) fail('An ImageBitmap is detached and could not be cloned.'); } else if (kind === OFFSCREEN) {
      if (!faro.peek(x, name)) fail('An OffscreenCanvas could not be transferred because it was detached.');
      if (faro.peek(x, name, 1)) fail('An OffscreenCanvas could not be transferred because it had a rendering context.', 'InvalidStateError');
    } else if (isLocked(x, kind)) fail(`A ${name} could not be cloned because it was locked`);
    moved.set(x, kind === BUFFER ? -1 : gone.push(x) - 1);
  }
  /** Lo que solo se puede llevar. Dice si lo era. */
  const move = (x) => {
    const at = moved.get(x);
    if (at >= 0) { out.push(PORT, at); return true; }
    const kind = movable(x);
    if (!kind) return false;
    if (kind === BITMAP) { if (!faro.peek(x, 'ImageBitmap')) fail('An ImageBitmap is detached and could not be cloned.'); out.push(BITMAP, ...faro.bitmapPixels(x)); return true; }
    return fail(`A${kind === OFFSCREEN ? 'n' : ''} ${MOVABLE[kind]} could not be cloned because it was not transferred.`);
  };
  const write = (x) => {
    if (typeof x === 'function' || typeof x === 'symbol') fail(`${show(x)} could not be cloned.`);
    if (typeof x === 'bigint') { out.push(BIGINT, String(x)); return; }
    if (x === null || typeof x !== 'object') { out.push(PLAIN, x); return; }
    if (seen.has(x)) { out.push(SEEN, seen.get(x)); return; }
    seen.set(x, seen.size);
    if (Array.isArray(x)) { const keys = Object.keys(x); out.push(ARRAY, x.length, keys.length); for (let i = 0; i < keys.length; i++) { out.push(keys[i]); write(x[keys[i]]); } return; }
    switch (classOf(x)) {
      case 'Object': {
        const own = faro.contents(x);
        if (!own) {
          // Casi todo es un objeto corriente: lo demás solo se mira en los que heredan de otra cosa.
          const above = getPrototypeOf(x);
          if (above === null || above === Object.prototype || getPrototypeOf(above) === null) { plain(x); return; }
          if (faro.isListing(x)) {
            if (!faro.isListing(x, 'FileList')) fail(`${x.constructor?.name} object could not be cloned.`);
            out.push(FILES, x.length); for (let i = 0; i < x.length; i++) write(x[i]);
            return;
          }
          const key = faro.keyParts(x);
          if (key) out.push(KEY, ...key); else if (faro.isPixels(x)) { out.push(PIXELS, x.width, x.height); write(x.data); } else if (!move(x)) plain(x);
          return;
        }
        const d = faro.blobData(x);
        if (d) { out.push(BLOB, d.type, d.bytes, d.name ?? null, d.at ?? 0); return; }
        if (move(x)) return;
        if (!shapes[own[0]]) fail(`${x.constructor?.name ?? own[0]} object could not be cloned.`);
        out.push(SHAPE, own.length, own[0]);
        for (let i = 1; i < own.length; i++) write(own[i]);
        return;
      }
      case 'Date': out.push(DATE, timeOf(x)); return;
      case 'RegExp': out.push(REGEXP, sourceOf(x), flagsOf(x)); return;
      case 'Map': { const all = new List(); eachOf(x, (v, k) => { all.push(k, v); }); out.push(MAP, all.length / 2); for (let i = 0; i < all.length; i++) write(all[i]); return; }
      case 'Set': { const all = new List(); eachIn(x, (v) => { all.push(v); }); out.push(SET, all.length); for (let i = 0; i < all.length; i++) write(all[i]); return; }
      case 'ArrayBuffer': if (isDetached(x)) fail('An ArrayBuffer is detached and could not be cloned.'); out.push(BUFFER, faro.fromArray(x)); return;
      case 'Boolean': case 'Number': case 'String': case 'BigInt': out.push(BOXED); write(x.valueOf()); return;
      case 'Arguments': plain(x); return;
      case 'Error': {
        if (faro.isException(x)) { out.push(EXCEPTION, x.message, x.name, typeof x.stack === 'string' ? x.stack : null); return; }
        const name = String(x.name ?? 'Error'), has = 'cause' in x;
        out.push(ERROR, Object.hasOwn(ERRORS, name) ? name : 'Error', x.message === undefined ? null : String(x.message), typeof x.stack === 'string' ? x.stack : null, has);
        if (has) write(x.cause);
        return;
      }
      default:
        if (ArrayBuffer.isView(x)) { if (isDetached(x.buffer)) fail('An ArrayBuffer is detached and could not be cloned.'); out.push(VIEW, viewName(x) ?? 'DataView', x.byteOffset, viewName(x) ? x.length : x.byteLength); write(x.buffer); return; }
        if (move(x)) return;
        fail(x === G || x === faro.view() || /^(Weak|Promise|Generator|Proxy)/.test(classOf(x)) ? `${show(x)} could not be cloned.` : `${x.constructor?.name ?? 'Object'} object could not be cloned.`);
    }
  };
  const plain = (x) => { const keys = Object.keys(x), at = out.push(OBJECT, 0) - 1; let count = 0; for (let i = 0; i < keys.length; i++) { const k = keys[i]; if (Object.hasOwn(x, k)) { out.push(k); write(x[k]); count++; } } out[at] = count; };
  write(value);
  // Hasta aquí ha podido fallar; ahora ya se puede quitar a su dueño lo que se va.
  if (!moved.size) return [gone, out];
  const bags = new List();
  moved.forEach((at, x) => { if (at < 0) detach(x); });
  for (let i = 0; i < gone.length; i++) take(gone[i], movable(gone[i]), bags);
  return [bags, out];
};
/** Le quita a un objeto lo que lleva y lo apunta en la lista, para que lo tenga otro. */
const take = (x, kind, bags) => {
  bags.push(kind);
  switch (kind) {
    case PORT: bags.push(release(x)); return;
    case BITMAP: bags.push(...faro.bitmapPixels(x)); faro.change(x, 'ImageBitmap', 0, null); return;
    case OFFSCREEN: bags.push(x.width, x.height, faro.peek(x, 'OffscreenCanvas', 2)); faro.change(x, 'OffscreenCanvas', 0, null); faro.change(x, 'OffscreenCanvas', 2, 0); return;
    case READABLE: bags.push(S.sendReadable(S.streamOf(x))); return;
    case WRITABLE: bags.push(S.sendWritable(S.writableOf(x))); return;
    default: { const t = S.transformOf(x); bags.push(S.sendReadable(t.readable), S.sendWritable(t.writable)); }
  }
};

/** Lo contrario. Devuelve el valor y los puertos que han venido con él. */
faro.unpack = ([bags, list]) => {
  let at = 0;
  const seen = [], moved = [], came = [], next = () => list[at++], keep = (x) => (seen[seen.length] = x);
  for (let i = 0; i < bags.length;) {
    const bag = () => bags[i++], kind = bag(), x = open(kind, bag);
    moved[moved.length] = x;
    if (kind === PORT) came[came.length] = x;
  }
  const put = (to, k, value) => Object.defineProperty(to, k, { value, writable: true, enumerable: true, configurable: true });
  const read = () => {
    switch (next()) {
      case PLAIN: return next();
      case BIGINT: return BigInt(next());
      case SEEN: return seen[next()];
      case ARRAY: { const out = keep(new Array(next())); for (let n = next(); n > 0; n--) put(out, next(), read()); return out; }
      case OBJECT: { const out = keep({}); for (let n = next(); n > 0; n--) put(out, next(), read()); return out; }
      case DATE: return keep(new Date(next()));
      case REGEXP: return keep(new RegExp(next(), next()));
      case MAP: { const out = keep(new PageMap()); for (let n = next(); n > 0; n--) putOf(out, read(), read()); return out; }
      case SET: { const out = keep(new PageSet()); for (let n = next(); n > 0; n--) addTo(out, read()); return out; }
      case ERROR: {
        const C = ERRORS[next()], message = next(), stack = next(), out = keep(message === null ? new C() : new C(message));
        Object.defineProperty(out, 'stack', { value: stack ?? undefined, writable: true, configurable: true });
        if (next()) Object.defineProperty(out, 'cause', { value: read(), writable: true, configurable: true });
        return out;
      }
      case BUFFER: return keep(faro.toArray(next()).buffer);
      case VIEW: { const i = keep(null) ?? seen.length - 1, C = VIEWS[next()], from = next(), length = next(), out = new C(read(), from, length); seen[i] = out; return out; }
      case BOXED: { const i = keep(null) ?? seen.length - 1; return (seen[i] = Object(read())); }
      case BLOB: { const type = next(), bytes = faro.toArray(next()), name = next(), lastModified = next(); return keep(name === null ? new Blob([bytes], { type }) : new File([bytes], name, { type, lastModified })); }
      case FILES: { const files = [], out = keep(faro.fileList(files)), count = next(); while (files.length < count) files[files.length] = read(); return out; }
      case PORT: return keep(moved[next()]);
      case BITMAP: return keep(faro.newBitmap(next(), next(), next()));
      case EXCEPTION: { const out = keep(new DOMException(next(), next())), stack = next(); Object.defineProperty(out, 'stack', { value: stack ?? undefined, writable: true, configurable: true }); return out; }
      case PIXELS: { const i = keep(null) ?? seen.length - 1, width = next(), height = next(); return (seen[i] = new G.ImageData(read(), width, height)); }
      case SHAPE: {
        const i = keep(null) ?? seen.length - 1, count = next(), name = next(), own = [];
        while (own.length < count - 1) own[own.length] = read();
        return (seen[i] = faro.record(shapes[name], name.includes('ReadOnly') ? name : `${name} ${name}ReadOnly`, ...own));
      }
      case KEY: { const list = []; for (let i = 0; i < faro.KEY_FIELDS; i++) list[i] = next(); return keep(faro.keyFrom(list)); }
      default: return undefined;
    }
  };
  return [read(), came];
};
/** El objeto nuevo que se queda con lo que llevaba otro. */
const open = (kind, bag) => {
  switch (kind) {
    case PORT: return adopt(bag());
    case BITMAP: return faro.newBitmap(bag(), bag(), bag());
    case OFFSCREEN: return faro.newOffscreen(bag(), bag(), bag());
    case READABLE: return S.receiveReadable(bag());
    case WRITABLE: return S.receiveWritable(bag());
    default: return S.receiveTransform(bag(), bag());
  }
};
/** Lo que hay que llevarse, que puede ir suelto o en `transfer`. */
const transferOf = (o, what) => {
  const all = new List();
  if (o === undefined || o === null) return all;
  let list = o, from = '';
  if (typeof o[Symbol.iterator] !== 'function') { list = o.transfer; from = "Failed to read the 'transfer' property from 'StructuredSerializeOptions': "; if (list === undefined) return all; }
  const wrong = (text) => { throw new TypeError(`Failed to execute ${what}: ${from}${text}`); };
  if (list === null || typeof list !== 'object' || typeof list[Symbol.iterator] !== 'function') wrong('The provided value cannot be converted to a sequence.');
  for (const x of list) { if (x === null || (typeof x !== 'object' && typeof x !== 'function')) wrong("Failed to convert value to 'object'."); all.push(x); }
  return all;
};
faro.transferOf = transferOf;
G.structuredClone = function structuredClone(value, options) {
  if (!arguments.length) throw new TypeError("Failed to execute 'structuredClone' on 'Window': 1 argument required, but only 0 present.");
  const what = "'structuredClone' on 'Window'";
  return faro.unpack(faro.pack(value, what, transferOf(options, what)))[0];
};

// ---------------------------------------------------------------------- puertos

// Cada puerto tiene un número, que es lo que viaja con los mensajes, y lleva consigo la lista de los que están en marcha en el mundo que lo creó: dice de
// quién es lo que llega. También puede atenderlo una función de esta parte.
const running = new Map(), made = Symbol('puerto'), idOf = (port) => faro.need(port, 'MessagePort');
class MessagePort extends EventTarget {
  constructor(key) { if (key !== made) throw new TypeError("Failed to construct 'MessagePort': Illegal constructor"); super(); }
  postMessage(message, options) {
    const id = idOf(this), what = "'postMessage' on 'MessagePort'";
    if (!arguments.length) throw new TypeError(`Failed to execute ${what}: 1 argument required, but only 0 present.`);
    const transfer = transferOf(options, what);
    if (transfer.includes(this)) faro.fail('DataCloneError', `Failed to execute ${what}: Port at index ${transfer.indexOf(this)} contains the source port.`);
    const packed = faro.pack(message, what, transfer);
    if (id) faro.postToPort(id, flat(packed));
  }
  start() { const id = idOf(this), all = faro.peek(this, 'MessagePort', 1); if (id && !all.has(id)) { all.set(id, this); faro.startPort(this, id); } }
  close() { const id = idOf(this); if (id) { release(this); faro.closePort(id); } }
}
Object.defineProperty(MessagePort.prototype, 'onmessage', { configurable: true, enumerable: true, get() { return faro.handler(this, 'message'); }, set(f) { faro.setHandler(this, 'message', typeof f === 'function' || (f && typeof f === 'object') ? f : null); this.start(); } });
faro.handlers(MessagePort.prototype, ['messageerror', 'close']);
const adopt = (id) => { const port = new MessagePort(made); faro.extend(port, 'MessagePort', [id, running]); return port; };
const release = (port) => { const id = idOf(port); faro.peek(port, 'MessagePort', 1).delete(id); faro.change(port, 'MessagePort', 0, 0); faro.leavePort(id); return id; };
faro.listen = (id, work) => { running.set(id, work); faro.startPort(null, id); };
faro.stopListening = (id) => { running.delete(id); faro.closePort(id); };
/** Un mensaje en una sola lista, que es como viaja: cuántos puertos, ellos y el resto. */
const flat = ([ports, list]) => { const out = new List(); out.push(ports.length); for (let i = 0; i < ports.length; i++) out.push(ports[i]); for (let i = 0; i < list.length; i++) out.push(list[i]); return out; };
const unflat = (list) => { const [ids, rest] = [new List(), new List()], first = 1 + list[0]; for (let i = 1; i < list.length; i++) (i < first ? ids : rest).push(list[i]); return [ids, rest]; };
faro.flat = flat; faro.unflat = unflat;
class MessageChannel { #one; #two; constructor() { const [a, b] = faro.newPorts(); this.#one = adopt(a); this.#two = adopt(b); } get port1() { return this.#one; } get port2() { return this.#two; } }
faro.hook('portMessage', (id, list) => {
  const port = running.get(id);
  if (!port) return;
  if (typeof port === 'function') { port(list); return; }
  const { 0: data, 1: ports } = faro.unpack(unflat(list));
  fire(port, 'message', faro.Events.MessageEvent, { data, ports: Object.freeze(ports) });
});
expose(MessagePort, MessageChannel);

class BroadcastChannel extends EventTarget {
  #name; #id;
  constructor(name) { if (!arguments.length) throw new TypeError("Failed to construct 'BroadcastChannel': 1 argument required, but only 0 present."); super(); this.#name = String(name); this.#id = faro.joinChannel(this.#name); channels.set(this.#id, this); }
  get name() { return this.#name; }
  postMessage(message) { if (!channels.has(this.#id)) faro.fail('InvalidStateError', "Failed to execute 'postMessage' on 'BroadcastChannel': Channel is closed"); faro.postToChannel(this.#id, flat(faro.pack(message, "'postMessage' on 'BroadcastChannel'"))); }
  close() { channels.delete(this.#id); faro.leaveChannel(this.#id); }
}
const channels = new Map();
faro.handlers(BroadcastChannel.prototype, ['message', 'messageerror']);
expose(BroadcastChannel);
faro.hook('channelMessage', (id, list, origin) => { const c = channels.get(id); if (c) fire(c, 'message', faro.Events.MessageEvent, { data: faro.unpack(unflat(list))[0], origin }); });
