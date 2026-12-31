export function context() { return this; }
export default function () { return typeof this; }
export const arrow = () => this;
export { context as method };
