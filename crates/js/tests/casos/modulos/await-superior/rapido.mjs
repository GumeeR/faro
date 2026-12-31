import { log } from './registro.mjs';
log('rápido');
queueMicrotask(() => log('micro de rápido'));
