import { log } from './registro.mjs';
import { a } from './a.mjs';
import { c } from './c.mjs';
log('b: empieza, c =', c);
export const readA = () => { try { return a; } catch (e) { return e.name; } };
log('b: antes de tiempo', readA());
export const b = await new Promise(resolve => setImmediate(() => resolve('B')));
log('b: termina');
