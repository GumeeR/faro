// Genera crates/url/tests/datos/{analizar,cambiar}.json con lo que contesta el analizador de URL de Node.
//   node herramientas/url-casos.mjs
import { writeFileSync } from 'node:fs';
let s = 12345n; // azar reproducible (SplitMix64)
const u64 = () => { s = (s + 0x9e3779b97f4a7c15n) & 0xffffffffffffffffn; let z = s; z = ((z ^ (z >> 30n)) * 0xbf58476d1ce4e5b9n) & 0xffffffffffffffffn; z = ((z ^ (z >> 27n)) * 0x94d049bb133111ebn) & 0xffffffffffffffffn; return z ^ (z >> 31n); };
const de = (a) => a[Number(u64() % BigInt(a.length))];
const partes = (u) => [u.href, u.origin, u.username, u.password, u.hostname, u.port, u.pathname, u.search, u.hash];
const analizar = (t, b) => { try { return partes(new URL(t, b ?? undefined)); } catch { return null; } };

const esquemas = ['http:', 'https:', 'HTTP:', 'ws:', 'wss:', 'ftp:', 'file:', 'mailto:', 'data:', 'javascript:', 'web+a:', 'a1+-.:', 'blob:', 'about:', '1a:', 'h ttp:', '', '', ''];
const barras = ['//', '//', '//', '/', '', '///', '\\\\', '/\\', '////', '\t//'];
const credenciales = ['', '', '', '', 'ana@', 'ana:clave@', ':clave@', '@', 'a@b@', 'a:b:c@', 'ñ:%41@', 'a b@', 'a/b@'];
const servidores = ['ejemplo.com', 'EJEMPLO.Com', 'ñandú.es', 'xn--and-6ma2c.es', 'xn--a', 'xn--', 'faß.de', 'Ⅷ.com', 'ｅｊ．com', 'a。b', 'a%2eb', 'a%00b', 'a b', 'a_b', 'a..b', '.a', 'a.', 'localhost', '127.0.0.1', '127.1', '0x7f.1', '017700000001', '256.1.1.1', '1.2.3.4.5', '4294967295', '4294967296',
  '1.2.3.', '1.2.3.4.', '0x', '0x.0x', '09', '1.2.3.09', 'a.1', 'a.0x1', '[::1]', '[::]', '[1:2:3:4:5:6:7:8]', '[1::8]', '[::ffff:1.2.3.4]', '[::1.2.3]', '[1:0:0:2:0:0:0:3]', '[1::2::3]', '[::g]', '[::1', '[1:2:3:4:5:6:7::]', '[::01.2.3.4]', '', '', 'a<b', 'a|b', 'a^b', 'a%b', '%zz', '中国.cn', 'a\u00adb.com', '\u200d.com', 'مثال.إختبار', '☃.net', 'I❤.ws', 'C:', 'c|', '*', "a'b", 'a!b', 'a{b}'];
const puertos = ['', '', '', '', ':', ':80', ':443', ':21', ':8080', ':0', ':65535', ':65536', ':00080', ':8a', ':-1', ': 80'];
const rutas = ['', '/', '/a/b', '/a/../b', '/a/./b/', '/a//b', '/../..', '/%2e%2E/a', '/.%2e/', '/a b', '/ñ', '/%zz', '/a\\b', '\\a\\..\\c', '/C:/a', '/C|/..', '/c:/../..', 'C:/x', 'c|/x', 'a', '../a', './a', '..', '.', '/a;p', "/a'b\"<>`{}^|", '/\u0000', '/a\tb\nc', '//b', '//b/c', '/.//b', '/a/b/../..//c', ' ', 'a:b', '/😀', '%', '/a/%2e'];
const consultas = ['', '', '?', '?a=1&b=ñ', "?a'b", '? "<>', '?a?b', '?a\\b', '?%zz'];
const fragmentos = ['', '', '#', '#f', '#ñ `<>"', '#a#b', '# '];
const bases = [null, null, 'http://ana:c@base.com:81/x/y/z?q#f', 'https://base.com/', 'file:///C:/x/y', 'file:///a/b', 'file://srv/a', 'mailto:x', 'web+a://h/p/q', 'web+a:/p/q', 'data:,x?y'];

const casos = [];
const meter = (t, b) => casos.push([t, b, analizar(t, b)]);
for (const h of servidores) { meter('http://' + h + '/p', null); meter('web+a://' + h + '/p', null); meter('file://' + h + '/p', null); }
for (const b of bases) for (const r of rutas) meter(r, b);
for (const r of rutas) for (const e of ['http://h', 'file://', 'web+a://h', 'web+a:', 'https:', 'ws:/']) meter(e + r, 'https://base.com/x/y');
for (let i = 0; i < 2600; i++) meter(de(esquemas) + de(barras) + de(credenciales) + de(servidores) + de(puertos) + de(rutas) + de(consultas) + de(fragmentos), de(bases));
for (let i = 0; i < 700; i++) { let t = ''; const n = Number(u64() % 14n); for (let j = 0; j < n; j++) t += de([...'http://a.b:1?#@[]%2e\\ \t|C']); meter(t, de(bases)); }
writeFileSync(new URL('../crates/url/tests/datos/analizar.json', import.meta.url), '[\n' + casos.map((c) => JSON.stringify(c)).join(',\n') + '\n]\n');

const cambios = [];
const valores = { protocol: [...esquemas, 'http', 'file', 'web+b', 'https:80'], username: ['', 'ana', 'ñ:@', 'a/b'], password: ['', 'x:y', ' '], host: [...servidores, 'h:81', 'h:99999', 'h:8a', 'h/p', 'h?q', 'h#f', 'h:', ':1'], hostname: [...servidores, 'h:81', 'h/p'],
  port: ['', '81', '80', '443', '99999', '8a', 'a', '0', ' 9'], pathname: [...rutas, '?a', '#b', 'a?b#c'], search: ['', '?', 'a', '?ñ', "'", '#x', ' '], hash: ['', '#', 'a', '#ñ', '`', ' '] };
const partida = ['http://ana:c@base.com:81/x/y?q#f', 'https://base.com/', 'file:///C:/x', 'file://srv/a', 'mailto:x@y', 'web+a://h:5/p', 'web+a:/p', 'web+a:///p', 'data:,x  ', 'web+a:/.//p'];
for (const u of partida) for (const [k, vs] of Object.entries(valores)) for (const v of vs) { const o = new URL(u); o[k] = v; cambios.push([u, k, v, partes(o)]); }
writeFileSync(new URL('../crates/url/tests/datos/cambiar.json', import.meta.url), '[\n' + cambios.map((c) => JSON.stringify(c)).join(',\n') + '\n]\n');
console.log(casos.length, 'análisis y', cambios.length, 'cambios');
