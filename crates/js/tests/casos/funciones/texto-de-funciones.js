// `toString` da el código tal y como está escrito.
function   raro ( a,b )  { /* dentro */ return a+b } // fuera
console.log(raro.toString());
console.log(String(async  x  =>  x));
console.log(String(class   A  { m ( ) { } static  #p = 1 }));
const o = {
  m ( ) { return 1 }, get   g ( ) { return 1 }, async  * ag ( ) { }, [ 'x' + 1 ] ( ) { }, f : function ( ) { },
  'a b' () { }, 5 () { },
};
for (const k of ['m', 'ag', 'x1', 'f', 'a b', '5']) console.log(o[k].toString());
console.log(Object.getOwnPropertyDescriptor(o, 'g').get.toString());
class B { constructor ( ) { } static  s ( ) { } get  a ( ) { return 1 } static  async   q ( ) { } }
console.log(
  B.s + '',
  B.prototype.constructor + '',
  B.q + '',
  Object.getOwnPropertyDescriptor(B.prototype, 'a').get + '',
);
console.log(
  Math.max + '',
  (() => { }).bind() + '',
  Object.getOwnPropertyDescriptor(Map.prototype, 'size').get + '',
  Symbol.prototype[Symbol.toPrimitive] + '',
  Function.prototype + '',
  Map + '',
  [][Symbol.iterator] + '',
);
console.log((function () { return `plantilla ${1}
con salto`; }).toString()); console.log(eval('(function/*a*/g/*b*/(/*c*/)/*d*/{/*e*/})').toString());
console.log(new Proxy(raro, {}) instanceof Function);
try { Function.prototype.toString.call({}); } catch (e) { console.log(e.name, e.message); }
console.log(Function.prototype.toString.call(new Proxy(raro, {})));
