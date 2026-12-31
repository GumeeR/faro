const list = [
  0, -0, 1, -1, 0.5, 1.5, 2.5, 1.005, 1.45, 8.345, 0.000001, 1e-10, 123.456, 1e21, 1e20, 123456789012345680000, 0.1,
  0.7, 999.9999, -1.5, 1e-7, NaN, Infinity, -Infinity, 5e-324, 1.7976931348623157e308, 10.235, 1.255,
];
for (const n of list) {
  console.log(
    n, n.toFixed(), n.toFixed(2), n.toFixed(10), n.toExponential(), n.toExponential(0), n.toExponential(5),
    n.toPrecision(), n.toPrecision(1), n.toPrecision(3), n.toPrecision(21),
  );
}
console.log(
  (0.1).toFixed(20), (1.23e-10).toFixed(2), (5e-324).toFixed(100).length, (0.1).toPrecision(100).length,
  (123.456).toFixed(100), (1e21).toFixed(2), (1e-21).toPrecision(5), (25).toExponential(0), (35).toExponential(0),
  (12345).toExponential(2), (0).toExponential(3), (0).toPrecision(4), (1e5).toPrecision(3), (123456).toPrecision(6),
  (0.00001).toPrecision(1), (0.000001).toPrecision(2), (0.0000001).toPrecision(2),
);
for (const [m, a] of [
  ['toFixed', -1], ['toFixed', 101], ['toExponential', -1], ['toExponential', 101], ['toPrecision', 0],
  ['toPrecision', 101], ['toFixed', NaN], ['toFixed', '2'], ['toFixed', 2.9],
]) try { console.log(m, a, (1.25)[m](a)); } catch (e) { console.log(m, a, e.name, e.message); }
console.log(
  NaN.toFixed(500 % 101), Infinity.toPrecision(3), (-0).toFixed(1), (-0).toExponential(1), (-0).toPrecision(2),
  (-1.5).toFixed(0), (-2.5).toFixed(0), (1000000000000000128).toFixed(0), (1000000000000000128).toString(),
);
try { NaN.toPrecision(200); console.log('ok'); } catch (e) { console.log(e.message); }
