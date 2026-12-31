for (const n of [
  0, 1, 255, -255, 0.5, 0.1, 1 / 3, 1e21, 1e-7, 123.456, 2 ** 53, 2 ** 70, -0.75, 1e100, 5e-324, NaN, Infinity, 1.1,
  4294967295.5,
]) console.log([2, 3, 8, 16, 20, 36].map(r => n.toString(r)).join(' '));
console.log(
  (35).toString(36), (-7).toString(2), (0.5).toString(2), (255).toString(undefined), (10).toString(10.9),
  (0).toString(2), (-0).toString(2), 1e21.toString(7), 0.000001.toString(36),
);
for (const r of [1, 37, 0, null, 'x', Infinity]) try { console.log((5).toString(r)); } catch (e) {
  console.log(e.name, e.message);
}
for (const n of [
  0n, 255n, -255n, 2n ** 100n, -(3n ** 50n),
]) console.log([2, 3, 8, 10, 16, 36].map(r => n.toString(r)).join(' '));
console.log(Number.prototype.toString.call(new Number(255), 16));
for (const v of ['1', null, {}]) try { Number.prototype.toString.call(v); } catch (e) { console.log(e.message); }
