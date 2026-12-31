// El nombre que tiene por dentro lo que crea `new Function`.
console.log(new Function('return typeof anonymous')());
console.log(String(new Function('a', 'return typeof anonymous')));
class A { get x() { return 1; } }
class B extends A { }
try { (function () { 'use strict'; new B().x = 1; })(); } catch (e) { console.log(e.message); }
