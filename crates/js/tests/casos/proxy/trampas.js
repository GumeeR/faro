// Qué trampas se llaman con cada operación, y en qué orden.
const log = [];
const handler = new Proxy({}, {
  get(_, trap) {
    return (target, ...args) => {
      const shown = args.map(
        a => a === proxy ? 'proxy' : typeof a === 'symbol' ? a.toString() : typeof a === 'object' && a !== null ? JSON.stringify(a) : String(a),
      );
      log.push(`${trap}(${shown.join(', ')})`);
      return Reflect[trap](target, ...args);
    };
  },
});
const target = { a: 1, get b() { return this === proxy; }, [Symbol('s')]: 2 };
const proxy = new Proxy(target, handler);
const show = (name, f, calls = log) => {
  log.length = 0;
  let result;
  try { result = f(); } catch (e) { result = `${e.name}: ${e.message}`; }
  console.log(name, '=>', result, '\n   ', [...calls].join('; '));
};
// Dentro de `with`, la norma pregunta `has` dos veces y V8 una. No importa cuántas, sino cuáles.
const distinct = { *[Symbol.iterator]() { yield* new Set(log); } };
show('leer', () => proxy.a);
show('leer un acceso', () => proxy.b);
show('leer lo que no hay', () => proxy.zzz);
show('escribir', () => { proxy.a = 2; return target.a; });
show('escribir algo nuevo', () => { proxy.c = 3; return Object.keys(target).join(); });
show('in', () => 'a' in proxy);
show('delete', () => delete proxy.c);
show('Object.keys', () => Object.keys(proxy).join());
show('Object.entries', () => Object.entries(proxy).join('|'));
show('getOwnPropertyNames', () => Object.getOwnPropertyNames(proxy).join());
show('hasOwn', () => Object.hasOwn(proxy, 'a'));
show('hasOwnProperty', () => Object.prototype.hasOwnProperty.call(proxy, 'a'));
show('propertyIsEnumerable', () => Object.prototype.propertyIsEnumerable.call(proxy, 'a'));
show('defineProperty', () => Object.defineProperty(proxy, 'd', { value: 1, configurable: true }) === proxy);
show('getOwnPropertyDescriptor', () => JSON.stringify(Object.getOwnPropertyDescriptor(proxy, 'd')));
show('getOwnPropertyDescriptors', () => Object.keys(Object.getOwnPropertyDescriptors(proxy)).length);
show('getPrototypeOf', () => Object.getPrototypeOf(proxy) === Object.prototype);
show('__proto__', () => proxy.__proto__ === Object.prototype);
show('setPrototypeOf', () => Object.setPrototypeOf(proxy, Object.prototype) === proxy);
show('instanceof', () => proxy instanceof Object);
show('isPrototypeOf', () => Object.prototype.isPrototypeOf(proxy));
show('isExtensible', () => Object.isExtensible(proxy));
show('isFrozen', () => Object.isFrozen(proxy));
show('isSealed', () => Object.isSealed(proxy));
show('spread', () => Object.keys({ ...proxy }).join());
show('assign desde', () => Object.keys(Object.assign({}, proxy)).join());
show('assign hacia', () => Object.assign(proxy, { a: 5, e: 6 }) === proxy);
show('desestructurar', () => { const { a, ...rest } = proxy; return a + Object.keys(rest).join(); });
show('for in', () => { const keys = []; for (const k in proxy) keys.push(k); return keys.join(); });
show('JSON.stringify', () => JSON.stringify(proxy));
show('toString', () => `${proxy}`);
show('Object.prototype.toString', () => Object.prototype.toString.call(proxy));
show('valueOf', () => proxy + 1);
show('++', () => proxy.a++);
show('+=', () => proxy.a += 10);
show('??=', () => proxy.nuevo ??= 1);
show('&&=', () => proxy.a &&= 7);
show('||=', () => proxy.a ||= 8);
show('with', () => new Function('p', 'with (p) { return a; }')(proxy), distinct);
show('typeof en with', () => new Function('p', 'with (p) { return typeof noExiste; }')(proxy), distinct);
show('escribir en with', () => new Function('p', 'with (p) { a = 9; } return p.a;')(proxy), distinct);
show('optional chaining', () => proxy?.a);
show('lookupGetter', () => typeof Object.prototype.__lookupGetter__.call(proxy, 'b'));
show('defineGetter', () => Object.prototype.__defineGetter__.call(proxy, 'g', () => 1));
show('groupBy', () => Object.keys(Object.groupBy([proxy], p => 'x')).join());
show('freeze', () => Object.freeze(proxy) === proxy);
show('escribir congelado', () => { 'use strict'; proxy.a = 1; });
show('preventExtensions', () => Object.preventExtensions(proxy) === proxy);
