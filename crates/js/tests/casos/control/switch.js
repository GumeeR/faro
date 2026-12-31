const log = [];
const v = x => (log.push(x), x);
const sw = x => {
  const r = [];
  switch (x) {
    case 1: r.push('uno');
    case 2: r.push('dos'); break;
    case '1': r.push('texto'); break;
    default: r.push('def');
    case 3: r.push('tres'); break;
    case NaN: r.push('nunca');
    case null: r.push('null');
  }
  return r.join();
};
for (const x of [1, 2, 3, '1', NaN, null, undefined, 4]) console.log(x, sw(x));
switch (v(3)) { case v(1): case v(2): log.push('no'); break; case v(3): log.push('sí'); break; case v(4): }
console.log(log.splice(0).join());
switch (5) { }
switch (v('solo')) { default: log.push('d'); }
console.log(log.splice(0).join());
switch (1) { default: log.push('def'); case 5: log.push('5'); break; case v(1): log.push('1'); }
console.log(log.splice(0).join());
switch (0) { case 0: let a = 1; { let a = 2; } console.log(a); break; case 1: const b = 1; }
switch (true) { case 1 > 2: console.log('no'); break; case 2 > 1: console.log('condición'); }
const day = d => { switch (d) { case 'l': case 'm': return 'laborable'; case 's': return 'fin de semana'; } };
console.log(day('l'), day('s'), day('x'));
for (const x of [1, 2, 3]) { switch (x) { case 2: continue; } console.log(x); }
l: switch (1) { case 1: for (; ;) break l; }
console.log(
  eval('switch (1) { case 1: "a"; break; case 2: "b" }'),
  eval('switch (9) { case 1: "a" }'),
  eval('switch (1) { case 1: "a"; case 2: "b"; default: }'),
);
switch (0) { case 0: function hoisted() { return 'h'; } }
console.log(hoisted());
switch (-0) { case 0: console.log('cero'); }
const big = n => {
  switch (n) {
    case 0: return 'a';
    case 1: return 'b';
    case 2: return 'c';
    case 3: return 'd';
    case 4: return 'e';
    case 5: return 'f';
    case 100: return 'g';
    case -1: return 'h';
    case 'x': return 'i';
    case 2 ** 40: return 'j';
    case 1.5: return 'k';
  }
  return '?';
};
console.log([0, 3, 5, 6, 100, -1, 'x', 2 ** 40, 1.5, -0, '0', 1n].map(big).join(''));
switch (Symbol.iterator) { case Symbol.iterator: console.log('símbolo'); }
switch (1n) { case 1: console.log('no'); break; case 1n: console.log('bigint'); }
nested: switch (1) { case 1: switch (2) { case 2: break nested; } console.log('nunca'); }
try { switch (1) { case x: let x; } } catch (e) { console.log(e.message); }
