import { count, inc, obj, get as leer } from './contador.mjs';
import * as ns from './contador.mjs';
console.log(count, ns.count); inc(); console.log(count, ns.count, leer()); obj.x = 5; console.log(ns.obj.x);
for (const f of [
  () => { count = 5; }, () => { count++; }, () => { ns.count = 5; }, () => { ns.nueva = 1; },
  () => { delete ns.count; }, () => { [count] = [1]; }, () => { ({ count } = {}); }, () => { for (count of [1]); },
  () => { ns = 1; },
]) try { f(); console.log('ok'); } catch (e) { console.log(e.name, e.message); }
const read = () => count;
inc();
console.log(read(), typeof count, count === ns.count, `${count}`, { count }, [count], leer?.());
{ const count = 'tapa'; console.log(count); }
console.log(
  (function () { return count; })(), eval('count'), (0, eval)('typeof count'), this, typeof arguments, typeof require,
  typeof module,
);
export let propia = 1;
import { propia as yo, cambia as cambiaYo } from './principal.mjs';
export function cambia() { propia++; }
cambiaYo(); console.log(yo, propia, cambiaYo === cambia);
