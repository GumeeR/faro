console.log(
  Number.MAX_VALUE, Number.MIN_VALUE, Number.MAX_SAFE_INTEGER, Number.MIN_SAFE_INTEGER, Number.EPSILON,
  Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY, Number.NaN,
);
for (const v of [
  1, 1.5, -0, 2 ** 53, 2 ** 53 - 1, -(2 ** 53), NaN, Infinity, '1', null, 1n, [1], new Number(1),
]) console.log(
  Number.isInteger(v),
  Number.isSafeInteger(v),
  Number.isFinite(v),
  Number.isNaN(v),
  typeof v === 'bigint' || (isFinite(v) + ' ' + isNaN(v)),
);
console.log(
  Number.parseFloat === parseFloat,
  Number.parseInt === parseInt,
  Object.getOwnPropertyDescriptor(Number, 'MAX_VALUE'),
);
try { isNaN(1n); } catch (e) { console.log(e.message); }
console.log(
  new Number(5), typeof Number('5'), typeof new Number('5'), new Number(5) == 5, new Number(5) === 5,
  Object(5) instanceof Number, (5).constructor === Number, 5..toString(), 5 .toString(),
);
class N extends Number { double() { return this * 2; } }
console.log(new N(4).double(), new N(4));
