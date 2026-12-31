// `assert`, con las comprobaciones corrientes.
const { inspect, isDeepStrictEqual } = require('node:util');

class AssertionError extends Error {
  name = 'AssertionError';
}

function check(ok, message, otherwise) {
  if (!ok) throw message instanceof Error ? message : new AssertionError(message ?? otherwise());
}

const both = (a, b) => `${inspect(a)} / ${inspect(b)}`;
const assert = (value, message) => check(value, message, () => `The expression evaluated to a falsy value: ${inspect(value)}`);

module.exports = Object.assign(assert, {
  AssertionError,
  ok: assert,
  equal: (a, b, message) => check(a == b, message, () => `Expected values to be loosely equal: ${both(a, b)}`),
  strictEqual: (a, b, message) => check(Object.is(a, b), message, () => `Expected values to be strictly equal: ${both(a, b)}`),
  notStrictEqual: (a, b, message) => check(!Object.is(a, b), message, () => `Expected values to be different: ${both(a, b)}`),
  deepEqual: (a, b, message) => check(isDeepStrictEqual(a, b), message, () => `Expected values to be equal: ${both(a, b)}`),
  deepStrictEqual: (a, b, message) => check(isDeepStrictEqual(a, b), message, () => `Expected values to be equal: ${both(a, b)}`),
  throws(action, message) {
    try {
      action();
    } catch {
      return;
    }
    check(false, typeof message === 'string' ? message : undefined, () => 'Missing expected exception.');
  },
});
assert.strict = assert;
