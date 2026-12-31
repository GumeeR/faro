// Borrar lo que no se puede, en modo estricto.
const check = f => {
  const text = String(f).slice(6);
  try {
    console.log(text, '→', f());
  } catch (e) {
    console.log(text, '→', e.name + ':', e.message);
  }
};
const d = 'b,c', a = 0;
check(() => delete d[a]);
check(() => { 'use strict'; return delete d[a]; });
check(() => { class C { [delete d[a]]() { } } return Object.getOwnPropertyNames(C.prototype); });
check(() => { class C extends (delete d[a], Object) { } });
check(() => { class C { static x = delete d[a]; } });
check(() => { class C { static { delete d[a]; } } });
check(() => { 'use strict'; return delete d.length; });
check(() => { 'use strict'; return delete d[5]; });
check(() => { 'use strict'; delete [].length; });
check(() => { 'use strict'; delete Object.prototype; });
check(() => { 'use strict'; delete Object.freeze([1])[0]; });
check(() => { 'use strict'; delete Object.freeze({ x: 1 }).x; });
check(() => { 'use strict'; delete (function () { }).prototype; });
check(() => { class C { [(undeclared = 1, 'x')]() { } } });
check(() => { class C extends (undeclared2 = 1, Object) { } });
check(() => { class C { [(function () { return this; })()]() { } } return Object.getOwnPropertyNames(C.prototype); });
check(() => { class C { [(() => { return typeof this; })()]() { } } return Object.getOwnPropertyNames(C.prototype); });
