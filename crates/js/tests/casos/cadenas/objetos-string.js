const o = new String('hola');
o.extra = 1;
console.log(
  typeof o, o.length, o[1], Object.keys(o), o == 'hola', o === 'hola', o + '!', o instanceof String,
  'x' instanceof String, JSON.stringify(o), JSON.stringify({ o }), o.valueOf() === 'hola',
);
(function () {
  'use strict';
  for (const f of [
    () => { o[0] = 'x'; },
    () => { o.length = 1; },
    () => { delete o[0]; },
    () => { 'abc'.length = 1; },
    () => { 'abc'[0] = 'x'; },
    () => { 'abc'.foo = 1; },
    () => { (5).foo = 1; },
    () => { Symbol().foo = 1; },
    () => { Object.defineProperty(o, 0, { value: 'z' }); },
  ]) try { f(); console.log('ok'); } catch (e) { console.log(e.name, e.message); }
})();
o[10] = 'diez';
console.log(
  Object.getOwnPropertyNames(o), 10 in o, 9 in o, o.hasOwnProperty(3), o.hasOwnProperty(4), Object.entries(o),
);
for (const k in o) console.log(k);
console.log(
  String(undefined), String(null), String(Symbol('x')), String([1, [2]]), String({}), new String() + '|',
  String() + '|',
);
try { new String(Symbol()); } catch (e) { console.log(e.message); }
try { '' + Symbol(); } catch (e) { console.log(e.message); }
try { `${Symbol()}`; } catch (e) { console.log(e.message); }
class S extends String { shout() { return this.toUpperCase() + '!'; } }
const x = new S('a');
console.log(x.shout(), x.length, x instanceof S, x, x.concat('b') instanceof S);
