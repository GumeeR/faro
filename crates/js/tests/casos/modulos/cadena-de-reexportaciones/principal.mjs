// Las variables se ven a través de cualquier número de reexportaciones, y las ambiguas desaparecen.
import * as final from './final.mjs';
import { value, first, second, set, Class, conflict } from './final.mjs';
import * as medio from './medio.mjs';
console.log(Object.keys(final), Object.keys(medio));
console.log(value, first, second, Class.name, conflict, 'default' in final, 'conflict' in medio, final.medio === medio);
set(2);
console.log(value, first, second, final.value, medio.first, medio.second);
console.log(Object.getOwnPropertyDescriptor(final, 'value'), Reflect.ownKeys(final).at(-1), final[Symbol.toStringTag]);
console.log(await import('./medio.mjs').then(ns => [ns === medio, ns.extra, ns.only]));
try { final.value = 5; } catch (e) { console.log(e.message); }
for (const key in final) if (key.length < 6) console.log(key);
