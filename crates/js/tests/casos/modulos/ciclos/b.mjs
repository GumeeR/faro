import { a, fnA } from './a.mjs';
import * as nsA from './a.mjs';
console.log('b empieza', typeof fnA, fnA());
try { a; } catch (e) { console.log(e.name, e.message); }
try { nsA.a; } catch (e) { console.log(e.name, e.message); }
try { Object.keys(nsA); } catch (e) { console.log(e.name, e.message); }
console.log(Object.getOwnPropertyNames(nsA), 'a' in nsA);
export const b = 'B';
export function fnB() { }
export const leeA = () => a;
