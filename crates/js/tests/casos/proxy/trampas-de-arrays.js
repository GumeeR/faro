// Un Proxy de un array sigue siendo un array para casi todo.
const log = [];
const make = target => new Proxy(target, new Proxy({}, {
  get: (_, trap) => (t, ...args) => {
    log.push(trap + ':' + String(typeof args[0] === 'symbol' ? args[0].description : args[0]));
    return Reflect[trap](t, ...args);
  },
}));
const show = (name, f) => {
  log.length = 0;
  let result;
  try { result = f(); } catch (e) { result = `${e.name}: ${e.message}`; }
  console.log(name, '=>', JSON.stringify(result), '\n   ', log.join(' '));
};
let target = [3, 1, 2], proxy = make(target);
show('isArray', () => Array.isArray(proxy));
show('length', () => proxy.length);
show('push', () => proxy.push(4));
show('pop', () => proxy.pop());
show('shift', () => proxy.shift());
show('unshift', () => proxy.unshift(9));
show('splice', () => proxy.splice(1, 1, 'x', 'y'));
show('sort', () => proxy.sort());
show('reverse', () => proxy.reverse());
show('fill', () => proxy.fill(0, 1, 2));
show('copyWithin', () => proxy.copyWithin(0, 1));
target = [1, 2, , 4]; proxy = make(target);
show('map', () => proxy.map(x => x * 2));
show('filter', () => proxy.filter(x => x > 1));
show('forEach', () => { let n = 0; proxy.forEach(x => n += x); return n; });
show('indexOf', () => proxy.indexOf(4));
show('includes', () => proxy.includes(undefined));
show('find', () => proxy.find(x => x === undefined));
show('join', () => proxy.join('-'));
show('concat', () => proxy.concat([5]));
show('concat de proxy', () => [0].concat(proxy));
show('slice', () => proxy.slice(1));
show('flat', () => [proxy].flat());
show('spread', () => [...proxy]);
show('Array.from', () => Array.from(proxy));
show('entries', () => [...proxy.entries()].length);
show('for of', () => { let n = 0; for (const x of proxy) n += x || 0; return n; });
show('desestructurar', () => { const [a, , ...b] = proxy; return [a, b]; });
show('JSON.stringify', () => JSON.stringify(proxy));
show('with', () => proxy.with(0, 7));
show('toSorted', () => proxy.toSorted());
show('toSpliced', () => proxy.toSpliced(0, 1));
show('at', () => proxy.at(-1));
show('reduce', () => proxy.reduce((a, b) => a + b));
show('length = 1', () => { proxy.length = 1; return target; });
show('species', () => {
  class Mine extends Array { }
  const p = make(new Mine(1, 2, 3));
  return p.map(x => x) instanceof Mine;
});
show('apply', () => Math.max.apply(null, make([5, 6])));
show('Promise.all', () => { Promise.all(make([1])); return 1; });
show('new Map', () => new Map(make([[1, 2]])).size);
show('Object.keys', () => Object.keys(make([1, 2])));
show('toString', () => String(make([1, [2, 3]])));
