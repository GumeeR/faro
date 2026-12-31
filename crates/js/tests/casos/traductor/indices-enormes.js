// Posiciones que no lo son, en una lista a la que se le ha quitado el principio.
const list = Array.from({ length: 60 }, (_, i) => i); for (let i = 0; i < 9; i++) list.shift();
const read = (from, at) => from[at], write = (to, at, v) => { to[at] = v; return to[at]; };
for (const at of [Infinity, 1e300, 4294967295, 4294967296, 2 ** 53, -1, -Infinity, NaN, 0.5, 3]) {
  const get = new Function('list', 'at', 'return list[at]'), set = new Function('list', 'at', 'v', 'list[at] = v; return list[at]');
  let seen, kept; for (let i = 0; i < 200; i++) { seen = get(list, at); kept = set(list, at, i); }
  console.log(String(at), seen, kept, list.length, read(list, at), write(list, at, 'x'));
}
console.log(Object.keys(list).slice(-9).join());
