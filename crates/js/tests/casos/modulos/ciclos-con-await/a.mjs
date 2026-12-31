import { log } from './registro.mjs';
import { b, readA } from './b.mjs';
log('a: empieza, b =', b);
export const a = await Promise.resolve('A');
log('a: termina, desde b se ve', readA());
