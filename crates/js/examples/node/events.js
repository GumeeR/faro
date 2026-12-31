// `EventEmitter`, sin los casos especiales. Es una función y no una clase porque mucho código hace `EventEmitter.call(this)`,
// y no guarda nada hasta que hace falta porque otro mucho solo hereda de su prototipo.
function EventEmitter() {}

const listeners = Symbol('listeners');
const listOf = (emitter, name) => emitter[listeners]?.get(name) ?? [];

function change(emitter, name, list) {
  if (!Object.hasOwn(emitter, listeners)) Object.defineProperty(emitter, listeners, { value: new Map() });
  if (list.length > 0) emitter[listeners].set(name, list);
  else emitter[listeners].delete(name);
  return emitter;
}

Object.assign(EventEmitter.prototype, {
  on(name, listener) {
    return change(this, name, [...listOf(this, name), listener]);
  },
  prependListener(name, listener) {
    return change(this, name, [listener, ...listOf(this, name)]);
  },
  once(name, listener) {
    const wrapper = (...args) => {
      this.off(name, wrapper);
      return Reflect.apply(listener, this, args);
    };
    wrapper.listener = listener;
    return this.on(name, wrapper);
  },
  off(name, listener) {
    const list = listOf(this, name);
    const at = list.findLastIndex(own => own === listener || own.listener === listener);
    return change(this, name, at < 0 ? list : list.toSpliced(at, 1));
  },
  removeAllListeners(name) {
    const names = name === undefined ? this.eventNames() : [name];
    for (const each of names) change(this, each, []);
    return this;
  },
  emit(name, ...args) {
    const list = listOf(this, name);
    if (list.length === 0 && name === 'error') throw args[0];
    for (const listener of list) Reflect.apply(listener, this, args);
    return list.length > 0;
  },
  eventNames() {
    return [...(this[listeners]?.keys() ?? [])];
  },
  listeners(name) {
    return listOf(this, name).map(own => own.listener ?? own);
  },
  listenerCount(name) {
    return listOf(this, name).length;
  },
  setMaxListeners() {
    return this;
  },
});
EventEmitter.prototype.addListener = EventEmitter.prototype.on;
EventEmitter.prototype.removeListener = EventEmitter.prototype.off;

module.exports = EventEmitter;
module.exports.EventEmitter = EventEmitter;
