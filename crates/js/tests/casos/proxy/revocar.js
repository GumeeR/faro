// Un Proxy revocado falla en todo menos en `typeof` y en la igualdad.
const t = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', `${e.name}: ${e.message}`); }
};
const { proxy, revoke } = Proxy.revocable({ a: 1 }, {});
console.log(proxy.a, typeof revoke, revoke.name === '', revoke.length);
console.log(revoke(), revoke());
t('get', () => proxy.a);
t('set', () => { proxy.a = 1; });
t('in', () => 'a' in proxy);
t('delete', () => delete proxy.a);
t('keys', () => Object.keys(proxy));
t('descriptor', () => Object.getOwnPropertyDescriptor(proxy, 'a'));
t('define', () => Object.defineProperty(proxy, 'a', {}));
t('getPrototypeOf', () => Object.getPrototypeOf(proxy));
t('setPrototypeOf', () => Object.setPrototypeOf(proxy, null));
t('isExtensible', () => Object.isExtensible(proxy));
t('preventExtensions', () => Object.preventExtensions(proxy));
t('isArray', () => Array.isArray(proxy));
t('typeof', () => typeof proxy);
t('===', () => proxy === proxy);
t('instanceof', () => proxy instanceof Object);
t('texto', () => String(proxy));
t('Object.prototype.toString', () => Object.prototype.toString.call(proxy));
t('for in', () => { for (const k in proxy); });
t('como clave de Map', () => new Map([[proxy, 1]]).get(proxy));
const f = Proxy.revocable(function () { }, {});
f.revoke();
t('typeof función', () => typeof f.proxy);
t('llamar', () => f.proxy());
t('new', () => new f.proxy());
t('new Proxy sobre uno revocado', () => typeof new Proxy(proxy, {}));
t('manejador revocado', () => typeof new Proxy({}, proxy));
t('sin new', () => Proxy({}, {}));
t('sin objeto', () => new Proxy(1, {}));
t('sin manejador', () => new Proxy({}));
t('prototype', () => Proxy.prototype);
t('length y name', () => [Proxy.length, Proxy.name].join());
t('extends', () => { class P extends Proxy { } });
