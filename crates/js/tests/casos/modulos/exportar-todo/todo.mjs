export * from './uno.mjs';
export * from './dos.mjs';
export * as anidado from './uno.mjs';
export { x as renombrada } from './uno.mjs';
export { z as 'nombre con espacios' } from './dos.mjs';
export { local as propia };
const local = 'propia';
export const y = 'tapa a la de uno';
