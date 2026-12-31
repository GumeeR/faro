import { b, fnB, leeA } from './b.mjs';
console.log('a empieza', typeof fnB, b);
export let a = 'A';
export function fnA() { return 'fnA ' + (() => { try { return a; } catch (e) { return e.message; } })(); }
export const leerB = () => b;
console.log('a termina', leeA());
