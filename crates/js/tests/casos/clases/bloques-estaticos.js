class A {
  static x = 1;
  static { this.y = this.x + 1; var local = 'var del bloque'; this.z = local; }
  static { this.w = typeof local; }
  static #p = 5;
  static { A.read = o => o.#p; }
  static ['m']() { return super.toString === Function.prototype.toString; }
  static { this.sup = super.name; }
}
console.log(A.y, A.z, A.w, A.read(A), A.sup, A.m());
let getX;
class B { #x; constructor(x) { this.#x = x; } static { getX = o => o.#x; } }
console.log(getX(new B(7)));
try { class C { static { throw new Error('en bloque'); } } } catch (e) { console.log(e.message); }
class D {
  static {
    const D2 = D;
    this.same = D2 === this;
    label: { break label; }
    try { null.x; } catch { this.caught = true; }
    for (let i = 0; i < 2; i++) this['i' + i] = i;
  }
}
console.log(D);
for (const code of [
  'class X { static { return; } }',
  'class X { static { await 1; } }',
  'class X { static { arguments; } }',
  'class X { static { let a; var a; } }',
  'class X { static { (() => arguments)(); } }',
  'class X { static { function f() { return arguments; } } }',
  'class X { static { yield; } }',
  'class X { static { super(); } }',
]) try { eval(code); console.log('ok'); } catch (e) { console.log(code, e.name, e.message); }
var this_ = this;
class E {
  static {
    console.log(this === E, this === this_, typeof new.target);
    { class Inner { static { console.log(this.name); } } }
  }
}
const order = [];
class F {
  static a = order.push('a');
  static { order.push('bloque 1'); }
  static b = order.push('b');
  static { order.push('bloque 2'); }
}
console.log(order.join());
console.log((class { static { this.v = (() => this.name)(); } static name = 'puesto'; }).v);
