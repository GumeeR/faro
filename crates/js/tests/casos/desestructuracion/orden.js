// En qué orden se evalúan claves, destinos, valores e iteradores.
const log = [];
const t = (n, v) => (log.push(n), v);
const target = name => new Proxy({}, { set(_, k, v) { log.push(`${name}.${String(k)}=${v}`); return true; } });
const source = { get a() { log.push('get a'); return undefined; }, get b() { log.push('get b'); return 2; } };
({
  [t('k1', 'a')]: t('o1', target('o1'))[t('p1', 'x')] = t('d1', 1),
  [t('k2', 'b')]: t('o2', target('o2'))[t('p2', 'y')] = t('d2', 9),
} = t('src', source));
console.log(log.splice(0).join(' '));
const iter = {
  [Symbol.iterator]() {
    log.push('iterator');
    let i = 0;
    return {
      next() {
        log.push('next');
        return { get done() { log.push('done'); return i++ > 1; }, get value() { log.push('value'); return i; } };
      },
      return() { log.push('return'); return {}; },
    };
  },
};
[t('o1', target('o1'))[t('p1', 'x')], t('o2', target('o2'))[t('p2', 'y')]] = iter;
console.log(log.splice(0).join(' '));
[t('o1', target('o1')).x, ...t('o2', target('o2')).y] = iter;
console.log(log.splice(0).join(' '));
[, , ,] = iter;
console.log(log.splice(0).join(' '));
try {
  [t('o', target('o'))[(() => { throw new Error('clave'); })()]] = iter;
} catch (e) { console.log(e.message, log.splice(0).join(' ')); }
try {
  [{ set x(v) { throw new Error('set'); } }.x] = iter;
} catch (e) { console.log(e.message, log.splice(0).join(' ')); }
function f(a = t('a'), { b = t('b') } = t('obj', {}), [c = t('c')] = t('arr', []), ...{ length }) {
  log.push('cuerpo');
  return length;
}
f();
console.log(log.splice(0).join(' '));
const { x = t('x'), y = t('y') } = { y: 1 };
const [{ z = t('z') } = t('dz', {})] = t('vacío', []);
console.log(log.splice(0).join(' '));
let i = 0;
const o = {};
({ a: o[i++], b: o[i++] } = { a: 'A', b: 'B' });
console.log(o, i);
var g = 1;
({ g = 2, h: g = g + 1 } = { g: 5 });
console.log(g);
let p, q;
({ p, ...q } = Object.defineProperty({ p: 1, r: 2 }, 'no', { value: 1 }));
console.log(p, q);
let s = [1, 2, 3];
({ length: s[0], 1: s[2] } = s);
console.log(s);
const { [`${t('tpl', 'k')}`]: tk = t('dk', 'kv') } = {};
console.log(tk, log.splice(0).join(' '));
