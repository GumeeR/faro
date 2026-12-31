// Qué propiedades miran, escriben y borran los métodos de Array, y en qué orden.
const watch = items => {
  const log = [];
  const proxy = new Proxy(items, {
    get(t, k, r) {
      if (typeof k !== 'symbol') log.push('get ' + k); else log.push('get @@' + k.description.slice(7));
      return Reflect.get(t, k, r);
    },
    set(t, k, v, r) { log.push(`set ${String(k)}=${String(v)}`); return Reflect.set(t, k, v, r); },
    has(t, k) { log.push('has ' + String(k)); return Reflect.has(t, k); },
    deleteProperty(t, k) { log.push('delete ' + String(k)); return Reflect.deleteProperty(t, k); },
    defineProperty(t, k, d) { log.push('define ' + String(k)); return Reflect.defineProperty(t, k, d); },
    getOwnPropertyDescriptor(t, k) { log.push('desc ' + String(k)); return Reflect.getOwnPropertyDescriptor(t, k); },
  });
  return [proxy, log];
};
const run = (name, items, ...args) => {
  const [proxy, log] = watch(items);
  let result;
  try { result = Array.prototype[name].apply(proxy, args); } catch (e) { result = e.name + ': ' + e.message; }
  console.log(name, args.map(String), '→', result === proxy ? 'él mismo' : result);
  console.log('   ', log.join(', '));
};
run('push', [1], 2, 3);
run('pop', [1, 2]);
run('pop', []);
run('shift', [1, , 3]);
run('unshift', [1, , 3], 0);
run('unshift', [1, 2]);
run('splice', [1, 2, 3, 4], 1, 2, 'x');
run('splice', [1, 2, 3], 1, 0, 'x', 'y');
run('splice', [1, 2, 3], 2);
run('splice', [1, 2]);
run('reverse', [1, , 3, 4]);
run('fill', [1, 2, 3], 'z', 1);
run('copyWithin', [1, , 3, 4, 5], 0, 1, 3);
run('copyWithin', [1, 2, 3, 4], 1, 0);
run('slice', [1, , 3], 1);
run('concat', [1, , 3], [4], 5);
run('indexOf', [1, , 3], 3);
run('lastIndexOf', [1, , 3], 1);
run('includes', [1, , 3], undefined);
run('join', [1, null, [2]], '-');
run('map', [1, , 3], x => x * 2);
run('filter', [1, , 3], x => x > 1);
run('find', [1, , 3], x => x === undefined);
run('findLast', [1, 2, 3], x => x < 3);
run('some', [1, , 3], x => x === 3);
run('every', [1, 2, 3], x => x < 2);
run('reduce', [, 1, 2], (a, b) => a + b);
run('reduceRight', [1, 2, ,], (a, b) => a + b);
run('flat', [1, [2, [3]], , 4]);
run('flatMap', [1, 2], x => [x, x]);
run('sort', [3, , 1, undefined, 2]);
run('at', [1, 2, 3], -1);
run('with', [1, 2, 3], 1, 'x');
run('toSorted', [3, 1, 2]);
run('toReversed', [1, , 3]);
run('toSpliced', [1, 2, 3], 1, 1, 'x', 'y');
run('keys', [1, 2]);
run('toString', [1, 2]);
run('toLocaleString', [1, null]);
