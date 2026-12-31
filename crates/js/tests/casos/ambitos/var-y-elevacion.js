// Las declaraciones `var` y `function` se elevan al principio de su función.
console.log(typeof a, typeof f, typeof g);
var a = 1;
function f() { return 'f'; }
var g = function () { return 'g'; };
console.log(a, f(), g());

function shadow() {
  console.log(a);
  if (false) { var a = 5; }
  console.log(a);
  for (var i = 0; i < 2; i++) var inner = i;
  console.log(i, inner);
}
shadow();

// La última función con el mismo nombre gana, y una `var` sin valor no la pisa.
function twice() { return 1; }
var twice;
function twice() { return 2; }
console.log(twice());
var twice = 3;
console.log(twice);

function parameters(x, y) {
  var x;
  console.log(x, y);
  function y() { }
  console.log(typeof y);
  var x = 'nuevo';
  return arguments[0];
}
console.log(parameters(1, 2));

(function () {
  console.log(typeof later, typeof laterFn);
  return;
  var later = 1;
  function laterFn() { }
})();

console.log((function (undefined) { return undefined; })(7));
console.log((function () { return typeof arguments; var arguments = 1; })());
console.log((function () { var arguments = 1; return arguments; })());
console.log((function (arguments) { return arguments; })('p'));
console.log((function () { function arguments() { } return typeof arguments; })());
