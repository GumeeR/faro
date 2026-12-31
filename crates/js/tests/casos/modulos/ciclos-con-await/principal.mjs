// Tres módulos que se necesitan entre sí y esperan a mitad: cada uno termina cuando han terminado los que necesita.
import { lines, log } from './registro.mjs';
import { a } from './a.mjs';
import { b } from './b.mjs';
import { c } from './c.mjs';
log('principal:', a, b, c);
const [one, two] = await Promise.all([import('./a.mjs'), import('./c.mjs')]);
log('otra vez:', one.a, two.c);
console.log(lines.join('\n'));
