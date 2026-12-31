// Pregunta a Chromium qué guarda con cada texto de `document.cookie` y de `Set-Cookie`, y lo apunta para las pruebas de `crates/http`.
//
//   ORACULO_ESTADO=… node herramientas/http_cookies.mjs
//
// Cada caso es [texto, por HTTP o no, lo que lee `document.cookie`, caducidad en segundos o nulo]. Las fechas se eligen cerca de hoy, porque
// el Chromium de referencia es Brave y no deja que ninguna cookie dure más de ciento ochenta días.
import { execFile } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { fileURLToPath } from 'node:url';

const casos = [
  'a=1', 'a', '=1', '=', '', ';', 'a=', 'a=1=2', ' a = 1 ', '\ta\t=\t1\t', 'a=1;b=2', 'a="1;2"', '"a"="1"', 'a=1,b=2', 'a b=c d', 'ñ=水', 'a=\u00a01', '=a=1', '==a', 'a=1\tb', 'a\tb=1',
  'a=\u0001', 'a\u007f=1', 'a=1\u0000b', 'a=1\nb=2', 'a=1\r', 'a=1; \u0001', 'a=1; path=/', 'a=1; PATH=/', 'a=1; path=/no', 'a=1; path=no', 'a=1; path=', 'a=1; path', 'a=1; path="/"', 'a=1; path=/no; path=/', 'a=1; path=/no; path',
  'a=1; domain=127.0.0.1', 'a=1; domain=.127.0.0.1', 'a=1; domain=0.0.1', 'a=1; domain=localhost', 'a=1; domain=', 'a=1; domain', 'a=1; domain=.', 'a=1; domain=x.es; domain=127.0.0.1', 'a=1; domain=127.0.0.1; domain=x.es', 'a=1; domain=x.es; domain=',
  'a=1; secure', 'a=1; Secure=no', 'a=1; httponly', 'a=1; samesite=strict', 'a=1; samesite=none', 'a=1; samesite=none; secure', 'a=1; samesite', 'a=1; samesite=raro',
  '__Secure-a=1', '__Secure-a=1; secure', '__secure-a=1', '__Host-a=1; secure', '__Host-a=1; secure; path=/', '__Host-a=1; path=/', '__Host-a=1; secure; path=/; domain=127.0.0.1', '__host-a=1; secure; path=/', '=__Host-a=1', '__Host-a', '=__Secure-', '__Host-=1; secure; path=/',
  '__Http-a=1; secure', '__Host-Http-a=1; secure; path=/',
  'a=1; max-age=0', 'a=1; max-age=-1', 'a=1; max-age=100', 'a=1; max-age=100x', 'a=1; max-age=+100', 'a=1; max-age= 100 ', 'a=1; max-age="100"', 'a=1; max-age=', 'a=1; max-age', 'a=1; max-age=1.5', 'a=1; max-age=99999999999999999999', 'a=1; max-age=-99999999999999999999', 'a=1; max-age=-',
  'a=1; max-age=0; max-age=100', 'a=1; max-age=100; max-age=0', 'a=1; max-age=100; max-age=x', 'a=1; max-age=100; expires=Thu, 01 Jan 1970 00:00:00 GMT', 'a=1; max-age=x; expires=Thu, 01 Jan 1970 00:00:00 GMT', 'a=1; expires=', 'a=1; expires',
  `a=${'x'.repeat(4095)}`, `a=${'x'.repeat(4096)}`, `a=${'ñ'.repeat(2047)}x`, `a=${'ñ'.repeat(2048)}`, `a=1; path=/${'x'.repeat(1023)}`, `a=1; path=/no; path=/${'x'.repeat(1024)}`, `a=1; samesite=${'x'.repeat(2000)}`, `a=1;${'x;'.repeat(5000)}path=/no`,
];
// Fechas: los formatos de verdad, variantes descuidadas y trozos al azar.
const DIA = 86_400_000, M = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'], S = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'];
let semilla = 7; const azar = (n) => (semilla = (semilla * 1103515245 + 12345) % 2147483648, Math.floor(semilla / 2147483648 * n)), uno = (l) => l[azar(l.length)], dd = (n) => String(n).padStart(2, '0');
const hoy = Date.now();
for (let i = 0; i < 400; i++) {
  const f = new Date(hoy + DIA + azar(175) * DIA + azar(86_400) * 1000), [d, m, a, H, N, G] = [f.getUTCDate(), M[f.getUTCMonth()], f.getUTCFullYear(), f.getUTCHours(), f.getUTCMinutes(), f.getUTCSeconds()], s = S[f.getUTCDay()];
  const hora = `${dd(H)}:${dd(N)}:${dd(G)}`;
  const fecha = [`${s.slice(0, 3)}, ${dd(d)} ${m} ${a} ${hora} GMT`, `${s}, ${dd(d)}-${m}-${dd(a % 100)} ${hora} GMT`, `${s.slice(0, 3)} ${m} ${String(d).padStart(2)} ${hora} ${a}`, `${d} ${m.toUpperCase()} ${a} ${H}:${N}:${G}`, `${a} ${m}ember ${d} ${hora}`,
    `${hora} ${d} ${m} ${a}`, `${dd(d)}/${m}/${a}, ${hora} +0200`, `${m}${d} ${a} ${hora}`, `${d}th ${m} ${a}x ${hora}pm`, `${s} ${a}-${m}-${dd(d)}T${hora}Z`, `${dd(d)} ${m} ${a} ${H}:${N}`, `${dd(d)} ${m} ${a} ${hora}.5`, `${dd(d)} ${f.getUTCMonth() + 1} ${a} ${hora}`,
    `"${dd(d)} ${m} ${a} ${hora}"`, `${dd(d)} ${m} ${a} ${H}:${N}:60`, `31 Feb ${a} ${hora}`, `0${dd(d)} ${m} ${a} ${hora}`, `${dd(d)} ${m} 0${a} ${hora}`, `${hora} ${hora} ${d} ${d} ${m} ${m} ${a}`][i < 38 ? i % 19 : azar(19)];
  const letras = [...fecha]; if (i >= 200) for (let k = 0; k < 1 + azar(2); k++) letras.splice(azar(letras.length), azar(2), uno(['', ' ', '-', ':', '9', 'x', ',', '\t', '/']));
  casos.push(`a=1; expires=${letras.join('')}`);
}
// Por HTTP se prueba lo que cabe en una cabecera y puede dar otro resultado.
const porHttp = casos.filter((c) => c.length < 5000 && !/[\0-\x08\n\r\x7f]/.test(c) && c).slice(0, 110);

const servidor = createServer((q, s) => {
  const m = /^\/pon\?(.*)/.exec(q.url);
  if (m) s.setHeader('set-cookie', Buffer.from(decodeURIComponent(m[1])).toString('latin1'));
  s.setHeader('content-type', 'text/html'); s.end(Buffer.from('<!doctype html><title>x</title>')); });
await new Promise((ok) => servidor.listen(0, '127.0.0.1', ok));
const base = `http://127.0.0.1:${servidor.address().port}`;
const enPagina = async (casos) => { const salida = [];
  const borrar = () => { for (const c of document.cookie.split('; ')) { const n = c.includes('=') ? c.split('=')[0] : ''; document.cookie = `${n}=x; max-age=0; path=/; secure`; } };
  borrar();
  for (const [texto, http] of casos) {
    if (http) await fetch('/pon?' + encodeURIComponent(texto)); else document.cookie = texto;
    const guardadas = await cookieStore.getAll(); salida.push([texto, http, document.cookie, guardadas[0]?.expires ? Math.floor(guardadas[0].expires / 1000) : null]);
    borrar(); }
  return salida; };
const todos = [...casos.map((c) => [c, false]), ...porHttp.map((c) => [c, true])], salida = [];
const preguntar = (g) => new Promise((ok, ko) => { const h = execFile(process.execPath, [fileURLToPath(new URL('./oraculo.mjs', import.meta.url)), 'evaluar', base + '/', `(${enPagina})(${JSON.stringify(g)})`], { maxBuffer: 1 << 26 }, (e, s, error) => (e ? ko(new Error(error || e.message)) : ok(JSON.parse(s)))); });
try { for (let i = 0; i < todos.length; i += 100) salida.push(...await preguntar(todos.slice(i, i + 100))); }
finally { servidor.closeAllConnections(); servidor.close(); }
writeFileSync(new URL('../crates/http/tests/datos/cookies.json', import.meta.url), `{"ahora": ${Math.floor(hoy / 1000)}, "casos": [\n${salida.map((c) => JSON.stringify(c)).join(',\n')}\n]}\n`);
console.log(`${salida.length} casos`);
