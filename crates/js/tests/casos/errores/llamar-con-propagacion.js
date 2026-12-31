// Lo que dice V8 cuando se llama con `...` a algo que no es una función.
const check = f => {
  const text = String(f).slice(6);
  try {
    console.log(text, '→', f());
  } catch (e) {
    console.log(text, '→', e.name + ':', e.message);
  }
};
let n = 5, o = { p: 5, f(...a) { return [this === o, ...a]; } }, u, a = [1, 2];
function* g() { }
const arrow = () => 1;
class K { constructor(...a) { this.a = a; } }
async function as() { }
check(() => n(...a, 1));
check(() => n(1, ...a));
check(() => n(...a, ...a));
check(() => o.p(...a, 1));
check(() => o.zz(...a, 1));
check(() => u(...a, 1));
check(() => new n(...a, 1));
check(() => new n(1, ...a));
check(() => new g(...a, 1));
check(() => new arrow(...a, 1));
check(() => new o.p(...a, 1));
check(() => new o.f(...a, 1));
check(() => new as(...a, 1));
check(() => new K(...a, 1));
check(() => new Math.max(...a, 1));
check(() => new u(...a, 1));
check(() => new {}(...a, 1));
check(() => new (class { static x = 1; }).x(...a, 1));
check(() => o.f(...a, 1));
check(() => o?.f(...a, 1));
check(() => o.zz?.(...a, 1));
check(() => n(...n, 1));
check(() => n(...n));
check(() => new n(...n, 1));
check(() => new n(...n));
check(() => new K(...n, 1));
check(() => new K(...n));
check(() => Math.max(...n, 1));
check(() => Math.max(...n));
check(() => Math.max(...null));
check(() => Math.max(...null, 1));
check(() => Math.max(...{}, 1));
check(() => Math.max(...{}));
check(() => K(...a, 1));
check(() => K(...a));
check(() => K());
check(() => 'x'(...a, 1));
check(() => null(...a, 1));
check(() => (() => { })()(...a, 1));
check(() => [1](...a, 1));
check(() => Symbol()(...a, 1));
check(() => 5n(...a, 1));
check(() => ({ x: 1 })(...a, 1));
check(() => new 'x'(...a, 1));
check(() => new (Symbol())(...a, 1));
check(() => new [1](...a, 1));
check(() => new null(...a, 1));
check(() => new (() => { })(...a, 1));
check(() => new (function () { }.bind())(...a, 1) instanceof Object);
check(() => new parseInt(...a, 1));
check(() => new parseInt(...a));
class D1 extends K { constructor() { super(...a, 1); } }
check(() => new D1().a);
class D2 extends null { constructor() { super(...a, 1); } }
check(() => new D2());
class D3 extends null { constructor() { super(...a); } }
check(() => new D3());
class D4 extends null { constructor() { super(1); } }
check(() => new D4());
