// Copias: `structuredClone`, los mensajes y lo que los lleva de un sitio a otro. Una copia es una lista seguida de valores sencillos, que es lo único
// que puede salir de un montón de JavaScript y entrar en otro.
const G = globalThis, { expose, fire } = faro;
const PLAIN = 0, BIGINT = 1, SEEN = 2, ARRAY = 3, OBJECT = 4, DATE = 5, REGEXP = 6, MAP = 7, SET = 8, ERROR = 9, BUFFER = 10, VIEW = 11, BOXED = 12, BLOB = 13, PORT = 14, PIXELS = 15, KEY = 16;
const ERRORS = { Error, EvalError, RangeError, ReferenceError, SyntaxError, TypeError, URIError };
const VIEWS = Object.fromEntries([Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, BigInt64Array, BigUint64Array, Float32Array, Float64Array, G.Float16Array, DataView].filter(Boolean).map((C) => [C.name, C]));

// De qué clase es un objeto lo dice lo que lleva dentro, no su prototipo: puede venir de otro documento, o tenerlo cambiado.
const { classOf } = faro, { call } = Function.prototype, method = (C, name) => call.bind(C.prototype[name]), getter = (C, name) => call.bind(Object.getOwnPropertyDescriptor(C.prototype, name).get);
const timeOf = method(Date, 'getTime'), entriesOf = method(Map, 'entries'), valuesOf = method(Set, 'values'), detach = method(ArrayBuffer, 'transfer'), isDetached = getter(ArrayBuffer, 'detached'), sourceOf = getter(RegExp, 'source'), flagsOf = getter(RegExp, 'flags');
const viewName = getter(Object.getPrototypeOf(Uint8Array), Symbol.toStringTag), isBuffer = (x) => classOf(x) === 'ArrayBuffer';
const show = (x) => (typeof x === 'symbol' || typeof x === 'function' ? String(x) : '#<' + (x?.constructor?.name ?? 'Object') + '>');

/** Convierte un valor en una lista. `what` es quien lo pide, para los errores, y `transfer`, lo que se va en vez de copiarse. */
faro.pack = (value, what, transfer = []) => {
  const out = [], seen = new Map(), moved = new Set(), ports = [];
  const fail = (text) => faro.fail('DataCloneError', `Failed to execute ${what}: ${text}`);
  for (const x of transfer) {
    if (moved.has(x)) fail(`${x instanceof MessagePort ? 'Message port' : 'ArrayBuffer'} at index ${transfer.indexOf(x, transfer.indexOf(x) + 1)} is a duplicate of an earlier ${x instanceof MessagePort ? 'port' : 'ArrayBuffer'}.`);
    if (!(x instanceof MessagePort) && !isBuffer(x)) throw new TypeError(`Failed to execute ${what}: Value at index ${transfer.indexOf(x)} does not have a transferable type.`);
    if (isBuffer(x) && isDetached(x)) fail(`An ArrayBuffer is detached and could not be cloned.`);
    if (x instanceof MessagePort && !idOf(x)) fail(`Value at index ${transfer.indexOf(x)} is an already detached port.`);
    moved.add(x);
  }
  const write = (x) => {
    if (typeof x === 'function' || typeof x === 'symbol') fail(`${show(x)} could not be cloned.`);
    if (typeof x === 'bigint') { out.push(BIGINT, String(x)); return; }
    if (x === null || typeof x !== 'object') { out.push(PLAIN, x); return; }
    if (seen.has(x)) { out.push(SEEN, seen.get(x)); return; }
    seen.set(x, seen.size);
    if (Array.isArray(x)) { const keys = Object.keys(x); out.push(ARRAY, x.length, keys.length); for (const k of keys) { out.push(k); write(x[k]); } return; }
    switch (classOf(x)) {
      case 'Object':
        if (x instanceof Blob) { const isFile = x instanceof File; out.push(BLOB, x.type, faro.bytesOf(x), isFile ? x.name : null, isFile ? x.lastModified : 0); } else if (faro.keyParts(x)) out.push(KEY, ...faro.keyParts(x)); else if (G.ImageData && x instanceof ImageData) { out.push(PIXELS, x.width, x.height); write(x.data); } else plain(x);
        return;
      case 'Date': out.push(DATE, timeOf(x)); return;
      case 'RegExp': out.push(REGEXP, sourceOf(x), flagsOf(x)); return;
      case 'Map': { const all = [...entriesOf(x)]; out.push(MAP, all.length); for (const [k, v] of all) { write(k); write(v); } return; }
      case 'Set': { const all = [...valuesOf(x)]; out.push(SET, all.length); all.forEach(write); return; }
      case 'ArrayBuffer': if (isDetached(x)) fail('An ArrayBuffer is detached and could not be cloned.'); out.push(BUFFER, faro.fromArray(x)); return;
      case 'Boolean': case 'Number': case 'String': case 'BigInt': out.push(BOXED); write(x.valueOf()); return;
      case 'Arguments': plain(x); return;
      case 'Error': {
        const name = String(x.name ?? 'Error'), has = 'cause' in x;
        out.push(ERROR, Object.hasOwn(ERRORS, name) ? name : 'Error', x.message === undefined ? null : String(x.message), typeof x.stack === 'string' ? x.stack : null, has);
        if (has) write(x.cause);
        return;
      }
      default:
        if (ArrayBuffer.isView(x)) { if (isDetached(x.buffer)) fail('An ArrayBuffer is detached and could not be cloned.'); out.push(VIEW, viewName(x) ?? 'DataView', x.byteOffset, viewName(x) ? x.length : x.byteLength); write(x.buffer); return; }
        if (x instanceof MessagePort) { if (!moved.has(x)) fail('A MessagePort could not be cloned because it was not transferred.'); out.push(PORT, idOf(x)); return; }
        fail(x === G || x === faro.view() || /^(Weak|Promise|Generator|Proxy)/.test(classOf(x)) ? `${show(x)} could not be cloned.` : `${x.constructor?.name ?? 'Object'} object could not be cloned.`);
    }
  };
  const plain = (x) => { const keys = Object.keys(x), at = out.push(OBJECT, 0) - 1; let count = 0; for (const k of keys) if (Object.hasOwn(x, k)) { out.push(k); write(x[k]); count++; } out[at] = count; };
  write(value);
  // Hasta aquí ha podido fallar; ahora ya se puede quitar a su dueño lo que se va.
  for (const x of moved) if (x instanceof MessagePort) ports.push(release(x)); else detach(x);
  return [ports, out];
};

/** Lo contrario. Devuelve el valor y los puertos que han venido con él. */
faro.unpack = ([ids, list]) => {
  let at = 0;
  const seen = [], ports = new Map(ids.map((id) => [id, adopt(id)])), next = () => list[at++], keep = (x) => (seen.push(x), x);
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
      case MAP: { const out = keep(new Map()); for (let n = next(); n > 0; n--) out.set(read(), read()); return out; }
      case SET: { const out = keep(new Set()); for (let n = next(); n > 0; n--) out.add(read()); return out; }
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
      case PORT: return keep(ports.get(next()));
      case PIXELS: { const i = keep(null) ?? seen.length - 1, width = next(), height = next(); return (seen[i] = new G.ImageData(read(), width, height)); }
      case KEY: { const list = []; for (let i = 0; i < faro.KEY_FIELDS; i++) list.push(next()); return keep(faro.keyFrom(list)); }
      default: return undefined;
    }
  };
  return [read(), [...ports.values()]];
};
const transferOf = (o) => (o === undefined || o === null ? [] : [...(typeof o[Symbol.iterator] === 'function' ? o : o.transfer ?? [])]);
faro.transferOf = transferOf;
G.structuredClone = function structuredClone(value, options) {
  if (!arguments.length) throw new TypeError("Failed to execute 'structuredClone' on 'Window': 1 argument required, but only 0 present.");
  return faro.unpack(faro.pack(value, "'structuredClone' on 'Window'", transferOf(options)))[0];
};

// ---------------------------------------------------------------------- puertos

// Cada puerto tiene un número, que es lo que viaja con los mensajes. Los que están en marcha se guardan aquí para saber de quién es lo que llega.
const ids = new WeakMap(), running = new Map(), made = Symbol('puerto'), idOf = (port) => ids.get(port) ?? 0;
class MessagePort extends EventTarget {
  constructor(key) { if (key !== made) throw new TypeError('Illegal constructor'); super(); }
  postMessage(message, options) {
    if (!arguments.length) throw new TypeError("Failed to execute 'postMessage' on 'MessagePort': 1 argument required, but only 0 present.");
    const transfer = transferOf(options);
    if (transfer.includes(this)) faro.fail('DataCloneError', "Failed to execute 'postMessage' on 'MessagePort': Port at index " + transfer.indexOf(this) + ' contains the source port.');
    const packed = faro.pack(message, "'postMessage' on 'MessagePort'", transfer);
    if (idOf(this)) faro.postToPort(idOf(this), flat(packed));
  }
  start() { const id = idOf(this); if (id && !running.has(id)) { running.set(id, this); faro.startPort(id); } }
  close() { const id = idOf(this); if (id) { release(this); faro.closePort(id); } }
}
Object.defineProperty(MessagePort.prototype, 'onmessage', { configurable: true, enumerable: true, get() { return faro.handler(this, 'message'); }, set(f) { faro.setHandler(this, 'message', typeof f === 'function' || (f && typeof f === 'object') ? f : null); this.start(); } });
faro.handlers(MessagePort.prototype, ['messageerror', 'close']);
const adopt = (id) => { const port = new MessagePort(made); ids.set(port, id); return port; };
const release = (port) => { const id = idOf(port); ids.delete(port); running.delete(id); faro.leavePort(id); return id; };
const flat = ([ports, list]) => [ports.length, ...ports, ...list], unflat = (list) => [list.slice(1, 1 + list[0]), list.slice(1 + list[0])];
faro.flat = flat; faro.unflat = unflat;
class MessageChannel { constructor() { const [a, b] = faro.newPorts(); this.port1 = adopt(a); this.port2 = adopt(b); } }
faro.hook('portMessage', (id, list) => {
  const port = running.get(id);
  if (!port) return;
  const [data, ports] = faro.unpack(unflat(list));
  fire(port, 'message', G.MessageEvent, { data, ports: Object.freeze(ports) });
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
faro.hook('channelMessage', (id, list, origin) => { const c = channels.get(id); if (c) fire(c, 'message', G.MessageEvent, { data: faro.unpack(unflat(list))[0], origin }); });
