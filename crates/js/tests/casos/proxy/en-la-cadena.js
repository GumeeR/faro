// Un Proxy como prototipo de un objeto corriente: `get`, `set` y `has` llegan con el objeto como receptor.
const log = [];
const proto = new Proxy({ heredada: 1, get yo() { return this.name; } }, {
  get(t, k, r) { log.push(`get ${String(k)} ${r === child}`); return Reflect.get(t, k, r); },
  set(t, k, v, r) { log.push(`set ${String(k)} ${v} ${r === child}`); return Reflect.set(t, k, v, r); },
  has(t, k) { log.push(`has ${String(k)}`); return Reflect.has(t, k); },
  getPrototypeOf(t) { log.push('getPrototypeOf'); return Reflect.getPrototypeOf(t); },
  ownKeys(t) { log.push('ownKeys'); return Reflect.ownKeys(t); },
  getOwnPropertyDescriptor(t, k) { log.push(`gopd ${String(k)}`); return Reflect.getOwnPropertyDescriptor(t, k); },
});
const child = Object.create(proto, { name: { value: 'hijo', writable: true, enumerable: true, configurable: true } });
const show = (name, f) => { log.length = 0; const r = f(); console.log(name, r, '|', log.join('; ')); };
show('propia', () => child.name);
show('heredada', () => child.heredada);
show('acceso heredado', () => child.yo);
show('no está', () => child.nada);
show('escribir propia', () => { child.name = 'otro'; return child.name; });
show('escribir nueva', () => { child.nueva = 1; return Object.hasOwn(child, 'nueva'); });
show('escribir otra vez', () => { child.nueva = 2; return child.nueva; });
show('in propia', () => 'name' in child);
show('in heredada', () => 'heredada' in child);
show('in nada', () => 'zz' in child);
show('delete', () => delete child.nueva);
show('instanceof', () => child instanceof Object);
show('for in', () => { const keys = []; for (const k in child) keys.push(k); return keys.join(); });
show('índice', () => child[3]);
show('escribir índice', () => { child[3] = 'tres'; return child[3]; });
show('toString', () => typeof child.toString);

// Las cachés no pueden saltarse un prototipo así, por muchas vueltas que se den.
let hits = 0;
const counting = Object.create(new Proxy({}, { get: () => ++hits }));
let sum = 0;
for (let i = 0; i < 100; i++) sum += counting.x;
console.log(hits, sum);
class Base { m() { return 'base'; } }
class Mid extends Base { }
Object.setPrototypeOf(Mid.prototype, new Proxy(Base.prototype, {
  get(t, k, r) { return k === 'm' ? () => 'interceptado' : Reflect.get(t, k, r); },
}));
const mid = new Mid();
console.log(mid.m(), mid.constructor === Mid, new Base().m());

// El objeto global también puede tenerlo.
const objectProto = Object.getPrototypeOf(globalThis);
console.log(objectProto !== null);
