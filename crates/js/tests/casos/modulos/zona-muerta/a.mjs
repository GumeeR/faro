import * as b from './b.mjs';
export let later = 'later de a';
export class Late {}
export function early() { return 'early de a'; }
export default later + '!';
export var hoisted = 'hoisted de a';
export { later as alias, b };
