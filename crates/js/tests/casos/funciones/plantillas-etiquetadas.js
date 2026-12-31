const tag = (s, ...v) => ({ s: [...s], raw: [...s.raw], v });
console.log(tag`a${1}b${2}c`, tag``, tag`${0}`, tag`\n\u0041\x41`, tag`\u{1F600}`);
console.log(tag`\unicode y \xg y \u{110000}`);
try { eval('`\\u`'); } catch (e) { console.log(e.name, e.message); }
const same = () => (s => s)`x${1}`;
console.log(
  same() === same(),
  (s => s)`x` === (s => s)`x`,
  Object.isFrozen(same()),
  Object.isFrozen(same().raw),
  Array.isArray(same()),
  Object.getOwnPropertyDescriptor(same(), 'raw'),
);
const seen = [];
for (let i = 0; i < 2; i++) seen.push((s => s)`en bucle`);
console.log(seen[0] === seen[1]);
const o = { p: 'yo', t(s, ...v) { return this.p + s.join('|') + v; } };
console.log(o.t`a${1}b`, o['t']`x`, (() => o.t)()`suelta`.startsWith?.('undefined'));
const html = (s, ...v) => s.reduce((a, p, i) => a + p + (i < v.length ? String(v[i]).replaceAll('<', '&lt;') : ''), '');
console.log(html`<b>${'<script>'}</b>${1 + 1}`);
const f = s => x => s[0] + x[0];
console.log(f`uno``dos`);
console.log(new (class { constructor(s) { this.s = s; } })`x`);
function C(s) { this.k = s?.[0]; }
console.log(new C`z`);
console.log(`línea 1
línea 2`, `\`${'anidada ' + `${'dentro ' + `${1}`}`}\``, `${{}}`, `${[1, [2, 3]]}`, `$${1}$`, `{}${'}'}`, `\${no}`, `a\
b`); console.log(tag`crlf\r\n fin`.raw);
let i = 0;
console.log(`${i++}${i++}${i++}`);
try { `${Symbol('x')}`; } catch (e) { console.log(e.message); }
console.log(`${{ toString: () => 'ts', valueOf: () => 'vo' }}`, '' + { toString: () => 'ts', valueOf: () => 'vo' });
try { (void 0)`x`; } catch (e) { console.log(e.name, e.message); }
try { o.nada`x`; } catch (e) { console.log(e.name, e.message); }
