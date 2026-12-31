export default class { static x = this.name; }
import C from './clase-anonima.mjs';
export const nombre = C.x;
