// Pregunta a Chromium cómo se comporta `fetch` con redirecciones, CORS, cookies, caché y referencias, y guarda lo que contesta.
//
//   ORACULO_ESTADO=… node herramientas/http_chromium.mjs
//
// Hay dos servidores locales. Con ellos salen tres orígenes: `{A}` (127.0.0.1, el de la página), `{A2}` (el mismo sitio en otro puerto) y `{B}`
// (localhost, otro sitio). Cada caso dice qué contesta cada ruta y qué pasos da la página; se apunta lo que llega a los servidores y lo que
// ve el guion. `crates/http/tests/contra_chromium.rs` repite los casos con el cliente de Faro y una red de mentira.
import { execFile } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { fileURLToPath } from 'node:url';

const CORS = { 'access-control-allow-origin': '*' };
const conPermiso = { 'access-control-allow-origin': '{A}', 'access-control-allow-credentials': 'true' };
const ir = (a, status = 302, extra = {}) => ({ status, headers: { location: a, ...extra } });
const bien = (headers = {}, body = 'hola') => ({ status: 200, headers, body });
const casos = [];
// rutas: { 'A/x': respuesta o lista de respuestas (la última se repite) }. pasos: [url, opciones] de fetch, { cookie: 'a=1' } o { leer: true }.
// Para `document.cookie`, Chromium usa la dirección con la que se cargó la página, que es la raíz: ahí van con `Path=/` y se borran entre casos.
const caso = (nombre, rutas, ...pasos) => casos.push({ nombre, rutas, pasos });

// ---------------------------------------------------------------- redirecciones
for (const status of [301, 302, 303, 307, 308]) for (const method of ['GET', 'POST', 'PUT', 'HEAD', 'DELETE'])
  caso(`${method} con ${status}`, { 'A/x': ir('y', status), 'A/y': bien() }, ['A/x', { method, headers: { 'x-a': '1', 'content-type': 'text/plain' }, ...(/^(POST|PUT)$/.test(method) ? { body: 'cuerpo' } : {}) }]);
for (const status of [300, 304, 305, 306]) caso(`${status} no redirige`, { 'A/x': ir('y', status), 'A/y': bien() }, ['A/x']);
caso('redirección sin Location', { 'A/x': { status: 302, headers: {}, body: 'aquí' } }, ['A/x']);
caso('Location vacía', { 'A/x': [ir('', 302), bien()] }, ['A/x']);
caso('Location con UTF-8', { 'A/x': ir('ñ?ñ'), 'A/%C3%B1': bien() }, ['A/x']);
caso('hereda el fragmento', { 'A/x': ir('y'), 'A/y': ir('z#dos'), 'A/z': bien() }, ['A/x#uno']);
caso('bucle', { 'A/x': ir('x') }, ['A/x']);
caso('redirige a data:', { 'A/x': ir('data:,hola') }, ['A/x']);
caso('redirige a una dirección imposible', { 'A/x': ir('http://[') }, ['A/x']);
caso('manual', { 'A/x': ir('y'), 'A/y': bien() }, ['A/x', { redirect: 'manual' }]);
caso('error', { 'A/x': ir('y'), 'A/y': bien() }, ['A/x', { redirect: 'error' }]);
caso('manual sin redirección', { 'A/x': bien() }, ['A/x', { redirect: 'manual' }]);
caso('authorization a otro origen', { 'A/x': ir('{A2}/y'), 'A2/y': bien(CORS) }, ['A/x', { headers: { authorization: 'clave' } }]);
caso('authorization al mismo', { 'A/x': ir('y'), 'A/y': bien() }, ['A/x', { headers: { authorization: 'clave' } }]);

// ---------------------------------------------------------------- CORS
caso('otro origen sin permiso', { 'B/x': bien() }, ['B/x']);
caso('otro origen con asterisco', { 'B/x': bien({ ...CORS, 'x-a': '1', 'content-type': 'text/css', etag: 'x' }) }, ['B/x']);
caso('otro origen con nombre', { 'B/x': bien({ 'access-control-allow-origin': '{A}' }) }, ['B/x']);
caso('otro origen con otro nombre', { 'B/x': bien({ 'access-control-allow-origin': '{A2}' }) }, ['B/x']);
caso('dos permisos', { 'B/x': bien({ 'access-control-allow-origin': '{A}, {A}' }) }, ['B/x']);
caso('cabeceras expuestas', { 'B/x': bien({ ...CORS, 'x-a': '1', 'X-B': '2', 'access-control-expose-headers': 'x-A' }) }, ['B/x']);
caso('exponer todo', { 'B/x': bien({ ...CORS, 'x-a': '1', 'access-control-expose-headers': '*' }) }, ['B/x']);
caso('exponer todo con cookies', { 'B/x': bien({ ...conPermiso, 'x-a': '1', 'access-control-expose-headers': '*' }) }, ['B/x', { credentials: 'include' }]);
caso('cookies con asterisco', { 'B/x': bien({ ...CORS, 'access-control-allow-credentials': 'true' }) }, ['B/x', { credentials: 'include' }]);
caso('cookies sin permiso', { 'B/x': bien({ 'access-control-allow-origin': '{A}' }) }, ['B/x', { credentials: 'include' }]);
caso('un error con permiso', { 'B/x': { status: 404, headers: CORS, body: 'no' } }, ['B/x']);
caso('no-cors', { 'B/x': bien({ 'x-a': '1' }) }, ['B/x', { mode: 'no-cors' }]);
caso('no-cors POST', { 'B/x': bien() }, ['B/x', { mode: 'no-cors', method: 'POST', body: 'a' }]);
caso('no-cors al mismo origen', { 'A/x': bien({ 'x-a': '1' }) }, ['A/x', { mode: 'no-cors' }]);
caso('no-cors con CORP', { 'B/x': bien({ 'cross-origin-resource-policy': 'same-origin' }), 'A2/x': bien({ 'cross-origin-resource-policy': 'same-site' }) },
  ['B/x', { mode: 'no-cors' }], ['A2/x', { mode: 'no-cors' }]);
caso('CORP same-site desde otro sitio', { 'B/x': bien({ 'cross-origin-resource-policy': 'same-site' }) }, ['B/x', { mode: 'no-cors' }]);
caso('CORP con CORS', { 'B/x': bien({ ...CORS, 'cross-origin-resource-policy': 'same-origin' }) }, ['B/x']);
caso('same-origin a otro', { 'B/x': bien(CORS) }, ['B/x', { mode: 'same-origin' }]);
caso('same-origin que redirige fuera', { 'A/x': ir('{B}/y'), 'B/y': bien(CORS) }, ['A/x', { mode: 'same-origin' }]);
caso('Set-Cookie no se ve', { 'A/x': bien({ 'set-cookie': 'a=1', 'x-a': '1' }) }, ['A/x']);

// ---------------------------------------------------------------- pregunta previa
const previa = (h = {}, status = 204) => ({ status, headers: { ...CORS, ...h } });
const porMetodo = (previa, respuesta) => ({ OPTIONS: previa, '*': respuesta });
const pone = (metodos, cabeceras) => ({ 'access-control-allow-methods': metodos, ...(cabeceras ? { 'access-control-allow-headers': cabeceras } : {}) });
caso('PUT con permiso', { 'B/x': porMetodo(previa(pone('PUT')), bien(CORS)) }, ['B/x', { method: 'PUT', body: 'a' }]);
caso('PUT sin permiso', { 'B/x': porMetodo(previa(pone('PATCH')), bien(CORS)) }, ['B/x', { method: 'PUT', body: 'a' }]);
caso('PUT con asterisco', { 'B/x': porMetodo(previa(pone('*')), bien(CORS)) }, ['B/x', { method: 'PUT', body: 'a' }]);
caso('DELETE con asterisco y cookies', { 'B/x': porMetodo({ status: 200, headers: { ...conPermiso, ...pone('*') } }, bien(conPermiso)) }, ['B/x', { method: 'DELETE', credentials: 'include' }]);
caso('DELETE con cookies', { 'B/x': porMetodo({ status: 200, headers: { ...conPermiso, ...pone('DELETE') } }, bien(conPermiso)) }, ['B/x', { method: 'DELETE', credentials: 'include' }]);
caso('cabeceras propias', { 'B/x': porMetodo(previa(pone('GET', 'X-B, x-a')), bien(CORS)) }, ['B/x', { headers: { 'x-b': '1', 'X-A': '2', accept: 'x/y' } }]);
caso('falta una cabecera', { 'B/x': porMetodo(previa(pone('GET', 'x-a')), bien(CORS)) }, ['B/x', { headers: { 'x-b': '1', 'x-a': '2' } }]);
caso('cabeceras con asterisco', { 'B/x': porMetodo(previa(pone('GET', '*')), bien(CORS)) }, ['B/x', { headers: { 'x-b': '1' } }]);
caso('JSON', { 'B/x': porMetodo(previa(pone('POST', 'content-type')), bien(CORS)) }, ['B/x', { method: 'POST', body: '{}', headers: { 'content-type': 'application/json' } }]);
caso('formulario sin preguntar', { 'B/x': bien(CORS) }, ['B/x', { method: 'POST', body: 'a=1', headers: { 'content-type': 'application/x-www-form-urlencoded' } }]);
caso('la previa contesta un error', { 'B/x': porMetodo(previa(pone('PUT'), 500), bien(CORS)) }, ['B/x', { method: 'PUT' }]);
caso('la previa redirige', { 'B/x': porMetodo(ir('{B}/y', 302, CORS), bien(CORS)), 'B/y': porMetodo(previa(pone('PUT')), bien(CORS)) }, ['B/x', { method: 'PUT' }]);
caso('la previa se recuerda', { 'B/x': porMetodo(previa({ ...pone('PUT'), 'access-control-max-age': '100' }), bien(CORS)) }, ['B/x', { method: 'PUT' }], ['B/x', { method: 'PUT' }]);
caso('la previa no se recuerda', { 'B/x': porMetodo(previa({ ...pone('PUT'), 'access-control-max-age': '0' }), bien(CORS)) }, ['B/x', { method: 'PUT' }], ['B/x', { method: 'PUT' }]);
caso('previa y redirección', { 'B/x': porMetodo(previa(pone('PUT')), ir('{A2}/y', 307, CORS)), 'A2/y': porMetodo(previa(pone('PUT')), bien(CORS)) }, ['B/x', { method: 'PUT', body: 'a' }]);

// ---------------------------------------------------------------- redirecciones entre orígenes
caso('de fuera a casa', { 'B/x': ir('{A}/y', 302, CORS), 'A/y': bien({ ...CORS, 'x-a': '1' }) }, ['B/x']);
caso('de fuera a casa sin permiso', { 'B/x': ir('{A}/y', 302, CORS), 'A/y': bien() }, ['B/x']);
caso('de casa a fuera', { 'A/x': ir('{B}/y'), 'B/y': bien(CORS) }, ['A/x']);
caso('de fuera a otro de fuera', { 'B/x': ir('{A2}/y', 302, CORS), 'A2/y': bien({ 'access-control-allow-origin': 'null' }) }, ['B/x']);
caso('la redirección no da permiso', { 'B/x': ir('{A}/y'), 'A/y': bien(CORS) }, ['B/x']);
caso('no-cors de fuera a casa', { 'B/x': ir('{A}/y'), 'A/y': bien() }, ['B/x', { mode: 'no-cors' }]);
caso('con usuario a otro origen', { 'A/x': ir('http://ana:clave@{B2}/y'), 'B/y': bien(CORS) }, ['A/x']);
caso('POST entre orígenes con 307', { 'A/x': ir('{B}/y', 307), 'B/y': bien(CORS) }, ['A/x', { method: 'POST', body: 'a' }]);

// ---------------------------------------------------------------- referencias
for (const referrerPolicy of ['no-referrer', 'no-referrer-when-downgrade', 'same-origin', 'origin', 'strict-origin', 'origin-when-cross-origin', 'strict-origin-when-cross-origin', 'unsafe-url'])
  caso(`referencia ${referrerPolicy}`, { 'A/x': bien(), 'A2/x': bien(CORS), 'B/x': bien(CORS) }, ['A/x', { referrerPolicy }], ['A2/x', { referrerPolicy }], ['B/x', { referrerPolicy }],
    ['A/x', { referrerPolicy, method: 'POST' }], ['B/x', { referrerPolicy, method: 'POST', mode: 'no-cors' }]);
caso('la redirección cambia la política', { 'A/x': ir('y', 302, { 'referrer-policy': 'no-referrer' }), 'A/y': bien() }, ['A/x']);
caso('la redirección pone varias políticas', { 'A/x': ir('{B}/y', 302, { 'referrer-policy': 'no-referrer, unsafe-url, rara' }), 'B/y': bien(CORS) }, ['A/x']);
caso('referencia elegida', { 'A/x': bien() }, ['A/x', { referrer: 'A/otra?q#f' }], ['A/x', { referrer: '' }]);

// ---------------------------------------------------------------- cookies
caso('cookies de ida y vuelta', { 'A/x': [bien({ 'set-cookie': ['a=1; Path=/', 'b=2; HttpOnly', 'c=3; Path=/otra'] }), bien()] }, ['A/x'], ['A/x'], { leer: true });
caso('la redirección pone cookies', { 'A/x': ir('y', 302, { 'set-cookie': 'a=1' }), 'A/y': bien() }, ['A/x']);
caso('sin credenciales', { 'A/x': bien({ 'set-cookie': 'a=1; Path=/' }) }, { cookie: 'z=1; path=/' }, ['A/x', { credentials: 'omit' }], { leer: true });
caso('otro puerto sin include', { 'A2/x': bien({ ...CORS, 'set-cookie': 'a=1; Path=/' }) }, { cookie: 'z=1; path=/' }, ['A2/x'], { leer: true });
caso('otro puerto con include', { 'A2/x': bien({ ...conPermiso, 'set-cookie': 'a=1; Path=/' }) }, { cookie: 'z=1; path=/; samesite=strict' }, ['A2/x', { credentials: 'include' }], { leer: true });
caso('otro sitio con include', { 'B/x': bien({ ...conPermiso, 'set-cookie': ['a=1', 'b=1; SameSite=None', 'c=1; SameSite=Strict'] }) }, ['B/x', { credentials: 'include' }], ['B/x', { credentials: 'include' }]);
caso('de casa a fuera con include', { 'A/x': ir('{A2}/y'), 'A2/y': bien(conPermiso) }, { cookie: 'z=1; path=/' }, ['A/x', { credentials: 'include' }]);
caso('de casa a fuera con same-origin', { 'A/x': ir('{A2}/y'), 'A2/y': bien(conPermiso) }, { cookie: 'z=1; path=/' }, ['A/x']);
caso('de fuera a casa con same-origin', { 'A2/x': ir('{A}/y', 302, conPermiso), 'A/y': bien({ 'access-control-allow-origin': 'null', 'access-control-allow-credentials': 'true' }) }, { cookie: 'z=1; path=/' }, ['A2/x']);

// ---------------------------------------------------------------- caché
const dos = (h, h2 = h) => [bien(h, 'uno'), bien(h2, 'dos')];
const fresca = { 'cache-control': 'max-age=100' };
for (const cache of ['default', 'no-store', 'reload', 'no-cache', 'force-cache'])
  for (const [que, h] of [['fresca', { ...fresca, etag: '"1"' }], ['caducada', { 'cache-control': 'max-age=0', etag: '"1"', 'last-modified': 'Sun, 06 Nov 1994 08:49:37 GMT' }], ['sin nada', {}]])
    caso(`caché ${cache} con una respuesta ${que}`, { 'A/x': dos(h) }, ['A/x'], ['A/x', { cache }], ['A/x']);
caso('only-if-cached sin nada', { 'A/x': bien() }, ['A/x', { cache: 'only-if-cached', mode: 'same-origin' }]);
caso('only-if-cached caducada', { 'A/x': dos({ 'cache-control': 'max-age=0' }) }, ['A/x'], ['A/x', { cache: 'only-if-cached', mode: 'same-origin' }]);
caso('304', { 'A/x': [bien({ 'cache-control': 'no-cache', etag: '"1"', 'x-a': 'uno', 'x-b': 'uno' }, 'uno'), { status: 304, headers: { 'x-a': 'dos', etag: '"1"', 'cache-control': 'max-age=100' } }] }, ['A/x'], ['A/x'], ['A/x']);
caso('no-store en la respuesta', { 'A/x': dos({ 'cache-control': 'no-store, max-age=100' }) }, ['A/x'], ['A/x']);
caso('Expires', { 'A/x': dos({ expires: 'Fri, 31 Dec 2100 00:00:00 GMT' }) }, ['A/x'], ['A/x']);
caso('Expires cero', { 'A/x': dos({ expires: '0', etag: 'x' }) }, ['A/x'], ['A/x']);
caso('heurística', { 'A/x': dos({ 'last-modified': 'Sun, 06 Nov 1994 08:49:37 GMT' }) }, ['A/x'], ['A/x']);
caso('301 sin decir nada', { 'A/x': [ir('y', 301), ir('z', 301)], 'A/y': bien(), 'A/z': bien() }, ['A/x'], ['A/x']);
caso('302 sin decir nada', { 'A/x': [ir('y', 302), ir('z', 302)], 'A/y': bien(), 'A/z': bien() }, ['A/x'], ['A/x']);
caso('302 con max-age', { 'A/x': [ir('y', 302, fresca), ir('z', 302)], 'A/y': bien(), 'A/z': bien() }, ['A/x'], ['A/x']);
caso('404 con max-age', { 'A/x': [{ status: 404, headers: fresca, body: 'uno' }, bien()] }, ['A/x'], ['A/x']);
caso('404 sin nada', { 'A/x': [{ status: 404, headers: { 'last-modified': 'Sun, 06 Nov 1994 08:49:37 GMT' }, body: 'uno' }, bien()] }, ['A/x'], ['A/x']);
caso('410 sin nada', { 'A/x': [{ status: 410, headers: {}, body: 'uno' }, bien()] }, ['A/x'], ['A/x']);
caso('Vary igual', { 'A/x': dos({ ...fresca, vary: 'X-A' }) }, ['A/x', { headers: { 'x-a': '1' } }], ['A/x', { headers: { 'x-a': '1' } }]);
caso('Vary distinto', { 'A/x': dos({ ...fresca, vary: 'X-A' }) }, ['A/x', { headers: { 'x-a': '1' } }], ['A/x', { headers: { 'x-a': '2' } }]);
caso('Vary asterisco', { 'A/x': dos({ ...fresca, vary: '*' }) }, ['A/x'], ['A/x']);
caso('POST borra lo guardado', { 'A/x': [bien(fresca, 'uno'), bien({}, 'post'), bien(fresca, 'dos')] }, ['A/x'], ['A/x', { method: 'POST' }], ['A/x']);
caso('POST con error no borra', { 'A/x': [bien(fresca, 'uno'), { status: 500, headers: {}, body: '' }, bien(fresca, 'dos')] }, ['A/x'], ['A/x', { method: 'POST' }], ['A/x']);
caso('POST no se guarda', { 'A/x': dos(fresca) }, ['A/x', { method: 'POST' }], ['A/x', { method: 'POST' }]);
caso('Pragma', { 'A/x': dos({ pragma: 'no-cache', 'last-modified': 'Sun, 06 Nov 1994 08:49:37 GMT' }) }, ['A/x'], ['A/x']);
caso('Age la deja sin tiempo', { 'A/x': dos({ ...fresca, age: '100' }) }, ['A/x'], ['A/x']);
caso('condición propia', { 'A/x': [bien({ ...fresca, etag: '"1"' }), { status: 304, headers: {} }] }, ['A/x'], ['A/x', { headers: { 'if-none-match': '"1"' } }]);
caso('cache-control propio no-cache', { 'A/x': dos(fresca) }, ['A/x'], ['A/x', { headers: { 'cache-control': 'no-cache' } }]);
caso('cache-control propio max-age=0', { 'A/x': dos({ ...fresca, etag: '"1"' }) }, ['A/x'], ['A/x', { headers: { 'cache-control': 'max-age=0' } }]);
caso('must-revalidate', { 'A/x': dos({ 'cache-control': 'must-revalidate', 'last-modified': 'Sun, 06 Nov 1994 08:49:37 GMT' }) }, ['A/x'], ['A/x']);
caso('fragmentos distintos', { 'A/x': dos(fresca) }, ['A/x#a'], ['A/x#b']);
caso('Range no usa la caché', { 'A/x': dos(fresca) }, ['A/x'], ['A/x', { headers: { range: 'bytes=0-1' } }]);

// ---------------------------------------------------------------- servidores
let puertos;
const origenes = () => ({ A: `http://127.0.0.1:${puertos[0]}`, A2: `http://127.0.0.1:${puertos[1]}`, B: `http://localhost:${puertos[0]}` });
const poner = (texto) => { const o = origenes(); return texto.replaceAll('{A}', o.A).replaceAll('{A2}', o.A2).replaceAll('{B}', o.B).replaceAll('{B2}', o.B.slice(7)); };
const quitar = (texto) => texto.replaceAll(`127.0.0.1:${puertos[0]}`, '127.0.0.1:1001').replaceAll(`127.0.0.1:${puertos[1]}`, '127.0.0.1:1002').replaceAll(`localhost:${puertos[0]}`, 'localhost:1001');
const INTERESAN = /^(accept|authorization|cookie|content-type|content-length|origin|referer|cache-control|pragma|if-.*|range|access-control-.*|sec-fetch-(site|mode|dest)|x-.*)$/;
const registros = casos.map(() => []), veces = casos.map(() => ({}));
const atender = (q, s) => { let cuerpo = '';
  q.on('data', (d) => (cuerpo += d));
  q.on('end', () => {
    const o = origenes(), quien = Object.keys(o).find((k) => o[k] === `http://${q.headers.host}`);
    const m = /^\/c(\d+)\/([^?]*)/.exec(q.url);
    if (!m || m[2] === 'pagina') { s.setHeader('content-type', 'text/html'); if (q.url === '/') s.setHeader('clear-site-data', '"cookies"'); s.end('<!doctype html><title>x</title>'); return; }
    const n = +m[1], clave = `${quien}/${m[2]}`;
    registros[n].push({ metodo: q.method, url: quitar(`http://${q.headers.host}${q.url}`), cabeceras: Object.fromEntries(Object.entries(q.headers).filter(([k]) => INTERESAN.test(k)).map(([k, v]) => [k, quitar(v)]).sort()), cuerpo });
    let r = casos[n].rutas[clave];
    if (r && '*' in r) r = r[q.method] ?? r['*'];
    if (Array.isArray(r)) { const i = (veces[n][clave] = (veces[n][clave] ?? -1) + 1); r = r[Math.min(i, r.length - 1)]; }
    r ??= { status: 404, headers: {}, body: '' };
    s.sendDate = false;
    for (const [k, v] of Object.entries(r.headers)) s.setHeader(k, Array.isArray(v) ? v : Buffer.from(poner(v)).toString('latin1'));
    s.writeHead(r.status); s.end(q.method === 'HEAD' || r.status === 304 || r.status === 204 ? undefined : r.body ?? ''); }); };
const servidores = [createServer(atender), createServer(atender)];
for (const s of servidores) await new Promise((ok) => s.listen(0, '127.0.0.1', ok));
// `localhost` puede ser también IPv6: allí tiene que contestar el mismo.
puertos = servidores.map((s) => s.address().port);
const enV6 = createServer(atender); await new Promise((ok) => enV6.listen(puertos[0], '::1', ok));

// Lo que corre dentro de la página. Un paso detrás de otro, con la dirección del documento cambiada para que cada caso tenga su carpeta.
const enPagina = async (casos, O) => {
  const salida = [];
  for (const { n, pasos } of casos) {
    history.replaceState(null, '', `/c${n}/pagina?q#f`);
    const url = (t) => t.replace(/^(A2|A|B)\//, (_, o) => `${O[o]}/c${n}/`), vistos = [];
    for (const paso of pasos) {
      if (paso.cookie) { document.cookie = paso.cookie; continue; }
      if (paso.leer) { vistos.push(document.cookie); continue; }
      const [a, o = {}] = paso;
      try { const r = await fetch(url(a), { ...o, ...('referrer' in o ? { referrer: url(o.referrer) } : {}) });
        vistos.push({ tipo: r.type, estado: r.status, url: r.url, redirigida: r.redirected, cabeceras: Object.fromEntries([...r.headers].filter(([k]) => !/^(connection|keep-alive|transfer-encoding|content-length)$/.test(k))), cuerpo: await r.text() });
      } catch (e) { vistos.push('error'); } }
    for (const c of document.cookie.split('; ')) document.cookie = c.split('=')[0] + '=; path=/; max-age=0';
    salida.push(vistos); }
  return salida; };
const oraculo = fileURLToPath(new URL('./oraculo.mjs', import.meta.url));
const preguntar = (grupo) => new Promise((ok, ko) => execFile(process.execPath, [oraculo, 'evaluar', `${origenes().A}/`, `(${enPagina})(${JSON.stringify(grupo)}, ${JSON.stringify(origenes())})`],
  { maxBuffer: 1 << 26 }, (e, salida, error) => (e ? ko(new Error(error || e.message)) : ok(JSON.parse(salida)))));
// Las rutas relativas de Location cuelgan de la carpeta del caso; las absolutas hay que llevarlas a ella.
casos.forEach((c, n) => { const arreglar = (r) => { if (Array.isArray(r)) return r.forEach(arreglar); if ('*' in r) return Object.values(r).forEach(arreglar);
  if (r.headers?.location) r.headers = { ...r.headers, location: r.headers.location.replace(/(\{\w+\})\//, `$1/c${n}/`) }; }; Object.values(c.rutas).forEach(arreglar); });
try {
  const POR_VEZ = 40;
  for (let i = 0; i < casos.length; i += POR_VEZ) {
    const grupo = casos.slice(i, i + POR_VEZ).map(({ pasos }, j) => ({ n: i + j, pasos }));
    (await preguntar(grupo)).forEach((v, j) => { casos[i + j].visto = JSON.parse(quitar(JSON.stringify(v))); });
  }
} finally { for (const s of [...servidores, enV6]) { s.closeAllConnections(); s.close(); } }
const fijas = (t) => t.replaceAll('{A2}', 'http://127.0.0.1:1002').replaceAll('{A}', 'http://127.0.0.1:1001').replaceAll('{B2}', 'localhost:1001').replaceAll('{B}', 'http://localhost:1001');
const lineas = casos.map((c, n) => fijas(JSON.stringify({ n, nombre: c.nombre, rutas: c.rutas, pasos: c.pasos, visto: c.visto, recibido: registros[n] })));
writeFileSync(new URL('../crates/http/tests/datos/chromium.json', import.meta.url), `[\n${lineas.join(',\n')}\n]\n`);
console.log(`${casos.length} casos`);
