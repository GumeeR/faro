// Lo que devuelve `exec`: índices, grupos con nombre, grupos que no participan.
console.log(/(a)|(b)/.exec('b'), /(?<año>\d{4})-(?<mes>\d\d)/.exec('hoy es 2025-03-14'));
console.log(/(?<año>\d{4})-(?<mes>\d\d)?/d.exec('hoy es 2025-').indices);
const m = /(?<z>.)(?<a>.)(?<__proto__>.)?/d.exec('xy');
console.log(Object.getOwnPropertyNames(m), Object.getOwnPropertyDescriptor(m, 'groups'), Object.getPrototypeOf(m.groups), Object.keys(m.groups));
console.log(Object.getOwnPropertyDescriptor(m.groups, 'z'), Object.getOwnPropertyDescriptor(m.indices, 'groups'), m.indices.groups.z, Array.isArray(m.indices[0]));
console.log(/x/.exec('ax').groups, 'groups' in /x/.exec('x'), 'indices' in /x/.exec('x'));

// Nombres repetidos en alternativas distintas.
const fecha = /(?<a>\d{4})-(?<m>\d\d)|(?<m>\d\d)\/(?<a>\d{4})/;
for (const t of ['2025-03', '03/2025']) { const { groups } = fecha.exec(t); console.log(groups.a, groups.m, Object.keys(groups), t.replace(fecha, '$<m>.$<a>|$1|$2|$3|$4')); }
console.log('b'.replace(/(?<x>a)|(?<x>b)/, '[$<x>]'), /(?:(?<x>a)|(?<x>b))\k<x>/.test('bb'), /(?:(?<x>a)|(?<x>b))\k<x>/.test('ab'));

// Grupos dentro de repeticiones, miradas y referencias.
console.log(/(z)((a+)?(b+)?(c))*/.exec('zaacbbbcac'));
console.log(/(?=(a+))a*b\1/.exec('baaabac'), /(?<=(\d+)(\d+))$/.exec('1053'), /(?<!a)b/.exec('abb').index);
console.log(/(.*?)a(?!(a+)b\2c)\2(.*)/.exec('baaabaac'), /\1(a)/.exec('aa'), /(?:)/.exec(''));
console.log(/(?i:a)b/.test('Ab'), /(?i:a)b/.test('AB'), /(?-i:a)b/i.test('aB'), /(?-i:a)b/i.test('AB'));
console.log(/[\p{L}--[a-z]]/v.exec('abcD')[0], /^\p{RGI_Emoji}$/v.test('👨‍👩‍👧'), /[\q{abc|d}]/v.exec('xabc')[0], /\u{1F4A9}/u.test('💩'), /^.$/u.test('💩'), /^.$/.test('💩'));

// El argumento se convierte en texto.
console.log(/undefined/.exec(), /undefined/.test(), /null/.test(null), /\[object Object\]/.test({}), /^1,2$/.exec([1, 2])[0], /^12$/.test(12));
try { /a/.exec(Symbol('s')); } catch (e) { console.log(String(e)); }

// Cada vez que se evalúa un literal es otro objeto.
const nueva = () => /a/g;
const [p, q] = [nueva(), nueva()];
p.exec('a'); p.extra = 1;
console.log(p === q, p.lastIndex, q.lastIndex, q.extra);
for (let i = 0; i < 3; i++) { const re = /b/g; console.log(re.lastIndex, re.test('ab'), re.lastIndex); }
