console.log('último');
import './primero.mjs';
import { usa } from './segundo.mjs';
usa();
console.log(typeof local, local());
function local() { return 'local'; }
var v = 1;
let l = 2;
console.log(globalThis.v, globalThis.l, typeof globalThis.local);
try { noDeclarada = 1; } catch (e) { console.log(e.name, e.message); }
console.log((function () { return this; })(), (() => this)());
import { usa as repetida } from './segundo.mjs';
console.log(repetida === usa);
export { local as default };
export { local as otra };
export { };
import { } from './primero.mjs';
import './primero.mjs';
