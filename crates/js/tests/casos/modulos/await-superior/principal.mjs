import { log } from './registro.mjs';
import './rapido.mjs';
import { valor } from './lento.mjs';
import './otro.mjs';
log('principal ' + valor);
const x = await Promise.resolve('x'); log(x);
try { await Promise.reject('e'); } catch (e) { log(e); }
for await (const v of [1, 2]) log(v);
if (await true) { const y = await 5; log(y); }
export const z = await 'z';
await Promise.all([1, 2].map(async i => { await null; log('m' + i); }));
log(z);
