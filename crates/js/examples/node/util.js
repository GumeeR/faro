// `util`, con lo que más usan los paquetes. Dar formato a los valores lo hace el motor.
const { format, inspect } = require('node:internal');

inspect.custom = Symbol.for('nodejs.util.inspect.custom');

module.exports = {
  format,
  inspect,
  inherits(child, parent) {
    Object.defineProperty(child, 'super_', { value: parent, writable: true, configurable: true });
    Object.setPrototypeOf(child.prototype, parent.prototype);
  },
  promisify: action => (...args) =>
    new Promise((resolve, reject) => {
      action(...args, (error, value) => (error ? reject(error) : resolve(value)));
    }),
  deprecate: action => action,
  isDeepStrictEqual: (a, b) => inspect(a, { depth: Infinity }) === inspect(b, { depth: Infinity }),
};
