export let count = 0;
export const inc = () => { count++; };
export const obj = {};
function get() { return count; }
export { get };
