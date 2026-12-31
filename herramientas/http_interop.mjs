// Pone a Faro a hablar con servidores de verdad: los de Node, en esta máquina. HTTP/1.1 y HTTP/2, con y sin TLS, y WebSocket hecho a mano.
//
//   node herramientas/http_interop.mjs [--release]
//
// Las comprobaciones están en `crates/http/examples/interop.rs`, que es quien pide. Necesita `openssl` para los certificados, que solo viven
// mientras dura la prueba.
import { execFileSync, spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import http from 'node:http';
import http2 from 'node:http2';
import https from 'node:https';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { brotliCompressSync, constants, deflateSync, gzipSync } from 'node:zlib';

const relleno = (n) => { const b = Buffer.alloc(n); for (let i = 0; i < n; i++) b[i] = (i % 251) ^ ((i >> 10) & 255); return b; };
const COMO = { identity: (b) => b, gzip: gzipSync, deflate: deflateSync, br: (b) => brotliCompressSync(b, { params: { [constants.BROTLI_PARAM_QUALITY]: 4 } }) };
const espera = (ms) => new Promise((ok) => setTimeout(ok, ms));
const hayHueco = (s) => new Promise((ok) => { const listo = () => { s.off('drain', listo); s.off('close', listo); ok(); }; s.on('drain', listo); s.on('close', listo); });
const MEGA = Buffer.alloc(1 << 20, 'x');
let rechazos = 0;

async function atender(q, s) {
  const u = new URL(q.url, 'http://x'), n = +u.searchParams.get('n'), es2 = q.httpVersion === '2.0';
  switch (u.pathname) {
    case '/eco': case '/': s.end(`${q.method} ${q.url} ${JSON.stringify(q.headers)}`); return;
    case '/datos': { const como = u.searchParams.get('como'), cuerpo = COMO[como](relleno(n));
      s.setHeader('content-type', 'application/octet-stream'); if (como !== 'identity') s.setHeader('content-encoding', como);
      if (n % 2 === 0) s.setHeader('content-length', cuerpo.length);
      if (q.method === 'HEAD') return void s.end();
      // En trozos desiguales, para que no coincidan con nada.
      let paso = 1; for (let i = 0; i < cuerpo.length; i += paso, paso = Math.min(paso * 3, 100_000)) if (!s.write(cuerpo.subarray(i, i + paso))) await hayHueco(s);
      s.end(); return; }
    case '/repite': q.pipe(s); return;
    case '/pistas': s.writeEarlyHints({ link: '</a.css>; rel=preload' }); await espera(5); s.end('después'); return;
    case '/remolques': s.writeHead(200, { trailer: 'x-fin' }); s.write('con '); s.write('remolques'); s.addTrailers({ 'x-fin': '1' }); s.end(); return;
    case '/redirige': s.writeHead(302, { location: '/eco' }); s.end('ve a otra parte'); return;
    case '/nada': s.writeHead(204); s.end(); return;
    case '/cabecera': s.setHeader('x-grande', 'x'.repeat(n)); s.end(); return;
    case '/corta': s.writeHead(200, { 'content-length': 1000 }); s.write('empieza'); await espera(10); if (es2) s.stream.close(http2.constants.NGHTTP2_INTERNAL_ERROR); else q.socket.destroy(); return;
    case '/corta-antes': if (es2) s.stream.close(http2.constants.NGHTTP2_INTERNAL_ERROR); else q.socket.destroy(); return;
    case '/tarda': await espera(+u.searchParams.get('ms')); s.end(u.searchParams.get('i')); return;
    case '/infinito': while (!s.destroyed && !s.writableEnded) { if (!s.write(MEGA)) await hayHueco(s); if (es2 && s.stream.destroyed) return; } return;
    case '/bruto': s.setHeader('content-length', n); for (let i = 0; i < n; i += MEGA.length) if (!s.write(MEGA)) await hayHueco(s); s.end(); return;
    // Contesta y cierra la sesión con un GOAWAY: la siguiente petición tiene que abrir otra.
    case '/adios': s.end('último'); s.stream.session.close(); return;
    // Rechaza una de cada dos sin mirarla, que es permiso para repetirla.
    case '/rechaza': if (rechazos++ % 2 === 0) s.stream.close(http2.constants.NGHTTP2_REFUSED_STREAM); else s.end('vale'); return;
    default: s.statusCode = 404; s.end();
  }
}

// WebSocket del lado del servidor: devuelve lo que recibe. Un texto que empieza por «parte» vuelve partido, con pings entre los trozos.
function conversar(q, socket) {
  const acepta = createHash('sha1').update(q.headers['sec-websocket-key'] + '258EAFA5-E914-47DA-95CA-C5AB0DC85B11').digest('base64');
  const elegido = q.headers['sec-websocket-protocol']?.split(', ').includes('eco') ? 'Sec-WebSocket-Protocol: eco\r\n' : '';
  socket.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${acepta}\r\n${elegido}\r\n`);
  const trama = (op, datos, fin = true) => { const n = datos.length, cabeza = n < 126 ? Buffer.from([0, n]) : n < 65536 ? Buffer.from([0, 126, n >> 8, n & 255]) : Buffer.concat([Buffer.from([0, 127]), (() => { const b = Buffer.alloc(8); b.writeBigUInt64BE(BigInt(n)); return b; })()]);
    cabeza[0] = (fin ? 0x80 : 0) | op; socket.write(Buffer.concat([cabeza, datos])); };
  let pendiente = Buffer.alloc(0);
  socket.on('error', () => {});
  socket.on('data', (d) => { pendiente = Buffer.concat([pendiente, d]);
    for (;;) { if (pendiente.length < 2) return;
      let n = pendiente[1] & 127, i = 2; if (n === 126) { if (pendiente.length < 4) return; n = pendiente.readUInt16BE(2); i = 4; } else if (n === 127) { if (pendiente.length < 10) return; n = Number(pendiente.readBigUInt64BE(2)); i = 10; }
      if (pendiente.length < i + 4 + n) return;
      const mascara = pendiente.subarray(i, i + 4), datos = Buffer.from(pendiente.subarray(i + 4, i + 4 + n)); for (let k = 0; k < n; k++) datos[k] ^= mascara[k & 3];
      const op = pendiente[0] & 15; pendiente = pendiente.subarray(i + 4 + n);
      if (op === 8) { trama(8, datos); socket.end(); return; }
      if (op === 10) continue;
      if (op === 1 && datos.subarray(0, 5).toString() === 'parte') { for (let k = 0; k < n; k++) { trama(k ? 0 : 1, datos.subarray(k, k + 1), k === n - 1); if (k % 5 === 0 && k < n - 1) trama(9, Buffer.from('¿sigues?')); } }
      else trama(op, datos); } });
}

const carpeta = mkdtempSync(join(tmpdir(), 'faro-http-'));
const certificado = (nombre) => { const [clave, cert] = [join(carpeta, `${nombre}.key`), join(carpeta, `${nombre}.pem`)];
  execFileSync('openssl', ['req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '30', '-subj', `/CN=${nombre}`, '-addext', 'subjectAltName=DNS:localhost', '-keyout', clave, '-out', cert], { stdio: 'ignore' });
  return { key: readFileSync(clave), cert: readFileSync(cert), ruta: cert }; };
const servidores = [];
try {
  const bueno = certificado('bueno'), ajeno = certificado('ajeno');
  const CABECERAS = { maxHeaderSize: 100_000 };
  servidores.push(http.createServer(CABECERAS, atender), https.createServer({ ...bueno, ...CABECERAS }, atender),
    http2.createSecureServer({ ...bueno, allowHTTP1: true, settings: { maxConcurrentStreams: 20 } }, atender), https.createServer(ajeno, atender));
  for (const s of servidores.slice(0, 2)) s.on('upgrade', conversar);
  for (const s of servidores) await new Promise((ok) => s.listen(0, 'localhost', ok));
  const orden = ['run', '-q', '-p', 'faro-http', '--example', 'interop', ...process.argv.slice(2), '--', ...servidores.map((s) => s.address().port), bueno.ruta];
  const hijo = spawn('cargo', orden, { cwd: fileURLToPath(new URL('..', import.meta.url)), stdio: 'inherit' });
  process.exitCode = await new Promise((ok) => hijo.on('close', (c) => ok(c ?? 1)));
} finally { rmSync(carpeta, { recursive: true }); for (const s of servidores) { s.closeAllConnections?.(); s.close(); } }
process.exit();
