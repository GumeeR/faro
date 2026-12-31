import { log } from './registro.mjs';
log('lento empieza');
await null; await null;
export const valor = await new Promise(r => queueMicrotask(() => r('v')));
log('lento termina');
