// `split`, `search`, `match` y `matchAll`.
const ver = (nombre, f) => { let r; try { r = f(); } catch (e) { r = String(e); } console.log(nombre, r); };
console.log('A<B>bold</B>and<CODE>coded</CODE>'.split(/<(\/)?([^<>]+)>/));
for (const [t, re] of [['', /a/], ['', /(?:)/], ['', /$/], ['abc', /(?:)/], ['abc', /(?=b)/], ['abc', /$/], ['abc', /^/], ['abc', /c/], ['abc', /a/], ['abc', /abc/], ['a1b2', /\d/], ['a1b2', /(\d)/], ['a1b2', /(\d)|(x)/], ['aaa', /a*?/], ['aaa', /a*/], ['aXbxc', /x/i], ['a\nb\r\nc', /\r?\n/], ['abc', /b/y], ['ab,c', /,/y], ['a,b,c', /,/g], ['💩a💩', /(?:)/], ['💩a💩', /(?:)/u], ['test', /(?:)/, -1], ['  a  b ', /\s*/], ['ab', /(?<=a)/], ['aab', /(?<=(a))/]])
  console.log(JSON.stringify(t), re, JSON.stringify(t.split(re)));
for (const limite of [undefined, 0, 1, 2, 3, 4, 100, -1, 1.9, NaN, null, '2', 2 ** 32 + 1, 2 ** 32]) console.log(limite, 'a1b2c3'.split(/(\d)/, limite));
ver('límite que lanza', () => 'a'.split(/a/, { valueOf() { throw 'límite'; } }));
ver('límite que cambia', () => { const re = /,/; return 'a,b;c'.split(re, { valueOf() { re.compile(';'); return 9; } }); });
ver('límite símbolo', () => 'a'.split(/a/, Symbol()));

console.log('abc'.search(/c/), 'abc'.search(/z/), 'abc'.search(), 'abc'.search('b'), 'a.c'.search('.c'), 'abc'.search(null), 'xnull'.search(null), 'abc'.search(/b/g));
console.log('abc'.match(), 'abc'.match(null), 'a.c'.match('.', 'g'), 'abc'.match(/z/), 'abc'.match(/z/g), 'a1a2'.match(/a(\d)/), 'a1a2'.match(/a(\d)/g), 'xundefined'.match(undefined)[0].length);
ver('match con objeto', () => 'a[b'.match({ toString: () => '\\[' }));
ver('match mal', () => 'a'.match('['));
ver('search mal', () => 'a'.search('(?'));
ver('matchAll mal', () => 'a'.matchAll('*'));

const it = 'a1b22'.matchAll(/([a-z])(?<n>\d+)/g);
console.log(it, Object.prototype.toString.call(it), it[Symbol.iterator]() === it, it.next(), it.next().value.groups.n, it.next(), it.next());
console.log([...'a1b2'.matchAll('\\d')].map((m) => m[0] + m.index), [...'aXbX'.matchAll('X')].length, [...'undefined'.matchAll()].length);
ver('matchAll sin g', () => 'a'.matchAll(/a/));
ver('matchAll directo sin g', () => [.../a/[Symbol.matchAll]('aaa')].length);
ver('matchAll marcas nulas', () => 'a'.matchAll({ [Symbol.match]: 1, flags: undefined }));
ver('matchAll cambia el original', () => { const re = /a/g; const i = 'aaa'.matchAll(re); re.compile('b'); return [...i].length; });
const proto = Object.getPrototypeOf(it);
console.log(Object.getOwnPropertyNames(proto), proto.next.length, proto.next.name, Object.getPrototypeOf(proto) === Object.getPrototypeOf(Object.getPrototypeOf([][Symbol.iterator]())));
ver('next ajeno', () => proto.next.call([][Symbol.iterator]()));
ver('next cambiado', () => { const i = 'aa'.matchAll(/a/g); i.next = () => ({ done: true }); return [...i].length; });
for (const m of 'k1=v1;k2=v2'.matchAll(/(\w+)=(\w+)/g)) { const [, k, v] = m; console.log(k, v, m.index); }
console.log(Array.from('abab'.matchAll(/b/g), (m) => m.index), 'a-b'.matchAll(/-/g).map((m) => m.index).toArray());
