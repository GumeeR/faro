const s = 'uno dos uno dos';
console.log(
  s.replace('uno', 'X'), s.replaceAll('uno', 'X'), s.replace('zz', 'X'), s.replaceAll('', '-'), s.replace('', '-'),
  ''.replace('', 'a'), ''.replaceAll('', 'a'), 'aaa'.replaceAll('aa', 'b'),
);
console.log(
  'abc'.replace('b', '[$&][$`][$\'][$$][$1][$0][$<x>][$'),
  'abcabc'.replaceAll('b', '<$`|$\'>'),
  'a.b.c'.replaceAll('.', '$$'),
  'aba'.replace('a', () => '$&'),
);
console.log(
  s.replace('dos', (...a) => JSON.stringify(a)),
  s.replaceAll('uno', (m, i, t) => `${m}${i}${t.length}`),
  s.replace('uno', () => undefined),
  s.replace('uno', undefined),
  s.replace('uno', null),
  'a undefined'.replace(undefined, 'x'),
  'x1y'.replace(1, 2),
);
for (const flags of [undefined, 'i']) try {
  'abc'.replaceAll({ [Symbol.match]: true, flags }, 'z');
} catch (e) { console.log(e.name, e.message); }
const log = [];
const pattern = {
  flags: 'g',
  [Symbol.replace](...a) { log.push('replace', ...a); return 'R'; },
  [Symbol.split](...a) { log.push('split', ...a); return 'S'; },
  [Symbol.match](...a) { log.push('match', ...a); return 'M'; },
  [Symbol.matchAll](...a) { log.push('matchAll', ...a); return 'MA'; },
  [Symbol.search](...a) { log.push('search', ...a); return 'SE'; },
};
console.log(
  'abc'.replace(pattern, 'z'), 'abc'.replaceAll(pattern, 'z'), 'abc'.split(pattern, 3), 'abc'.match(pattern),
  'abc'.matchAll(pattern), 'abc'.search(pattern), log.join(),
);
for (const bad of [
  { [Symbol.replace]: 1 },
  { [Symbol.match]: true, [Symbol.replace]: undefined },
]) for (const m of [
  'replace', 'replaceAll', 'includes', 'startsWith', 'endsWith',
]) try { console.log(m, 'a[object Object]'[m](bad, 'X')); } catch (e) { console.log(m, e.name); }
