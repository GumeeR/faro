export * from './origen.mjs';
export * from './otro.mjs';
export { value as first, default as Class } from './origen.mjs';
import { value } from './origen.mjs';
export { value as second };
export * from './medio.mjs';
