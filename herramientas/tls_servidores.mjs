// Lo común a `tls_grabar.mjs` y `tls_vivo.mjs`: levantar servidores de TLS en este equipo y hablarles con el ejemplo `conversar`.
import { spawn } from 'node:child_process';
import { readFileSync } from 'node:fs';
import net from 'node:net';
import tls from 'node:tls';
import { fileURLToPath } from 'node:url';

export const raiz = fileURLToPath(new URL('..', import.meta.url));
export const certificados = `${raiz}/crates/tls/tests/datos/certificados`;
const pem = (nombre) => readFileSync(`${certificados}/${nombre}.pem`, 'utf8');

/// La identidad de cada servidor de prueba: su cadena y su clave.
export const identidades = {
  rsa: { cert: 'sitio-rsa', raices: 'raiz-rsa' },
  p256: { cert: 'sitio', intermedias: ['intermedia'], raices: 'raiz' },
  p384: { cert: 'sitio-p384', raices: 'raiz-p384' },
  ed25519: { cert: 'sitio-ed25519', raices: 'raiz-ed25519' },
};
export const cadena = (id) => [id.cert, ...(id.intermedias ?? [])].map(pem).join('');
export const clave = (id) => `${certificados}/${id.cert}.key`;

// Contesta a «DAME n» con n bytes previsibles y se despide.
function atender(socket) {
  let texto = '';
  socket.on('error', () => {});
  socket.on('data', (trozo) => {
    texto += trozo.toString('latin1');
    const pedido = /^DAME (\d+)\n/.exec(texto);
    if (pedido) socket.end(Buffer.from(Array.from({ length: Number(pedido[1]) }, (_, i) => (i * 7 + (i >> 8)) & 255)));
  });
}

/// Un servidor de Node. Devuelve el puerto.
export function servidorNode(identidad, opciones = {}) {
  const id = identidades[identidad];
  const servidor = tls.createServer({ cert: cadena(id), key: readFileSync(clave(id)), ...opciones }, atender);
  servidor.on('tlsClientError', () => {});
  return new Promise((listo) => servidor.listen(0, '127.0.0.1', () => listo({ puerto: servidor.address().port, cerrar: () => servidor.close() })));
}

export const puertoLibre = () => new Promise((listo) => {
  const s = net.createServer().listen(0, '127.0.0.1', () => { const { port } = s.address(); s.close(() => listo(port)); });
});

/// Un servidor que es otro programa. `argumentos` recibe el puerto.
export async function servidorExterno(programa, argumentos, entorno = {}) {
  const puerto = await puertoLibre();
  const hijo = spawn(programa, argumentos(puerto), { stdio: ['pipe', 'pipe', 'pipe'], env: { ...process.env, ...entorno } });
  let registro = '';
  for (const s of [hijo.stdout, hijo.stderr]) s.on('data', (d) => { registro = (registro + d).slice(-4000); });
  let muerto = false;
  hijo.on('exit', () => { muerto = true; });
  // Está listo cuando acepta conexiones.
  for (let i = 0; i < 100 && !muerto; i++) {
    const abierto = await new Promise((listo) => {
      const s = net.connect(puerto, '127.0.0.1', () => { s.destroy(); listo(true); });
      s.on('error', () => listo(false));
    });
    if (abierto) return { puerto, cerrar: () => hijo.kill(), registro: () => registro };
    await new Promise((r) => setTimeout(r, 50));
  }
  hijo.kill();
  throw new Error(`${programa} no arranca:\n${registro}`);
}

/// El ejemplo `conversar`, que se queda abierto: una línea de entrada, `veces` líneas de respuesta.
export function conversador() {
  const hijo = spawn('cargo', ['run', '-q', '--release', '-p', 'faro-tls', '--example', 'conversar'], { cwd: raiz, stdio: ['pipe', 'pipe', 'inherit'] });
  const lineas = [], esperando = [];
  let resto = '';
  hijo.stdout.on('data', (d) => {
    const partes = (resto + d).split('\n');
    resto = partes.pop();
    for (const linea of partes) (esperando.shift() ?? ((l) => lineas.push(l)))(linea);
  });
  hijo.on('exit', () => esperando.splice(0).forEach((f) => f('error el programa ha terminado')));
  const linea = () => new Promise((listo) => (lineas.length ? listo(lineas.shift()) : esperando.push(listo)));
  return {
    async hablar(escenario) {
      hijo.stdin.write(`${Object.entries(escenario).filter(([, v]) => v !== undefined).map(([k, v]) => `${k}=${v}`).join(' ')}\n`);
      const respuestas = [];
      for (let i = 0; i < (escenario.veces ?? 1); i++) respuestas.push(await linea());
      return respuestas;
    },
    cerrar: () => hijo.stdin.end(),
  };
}

export const CIFRADOS_13 = ['TLS_AES_128_GCM_SHA256', 'TLS_AES_256_GCM_SHA384', 'TLS_CHACHA20_POLY1305_SHA256'];
/// Nombre de la IANA y de OpenSSL.
export const CIFRADOS_12 = ['ECDSA', 'RSA'].flatMap((tipo) => [
  [`TLS_ECDHE_${tipo}_WITH_AES_128_GCM_SHA256`, `ECDHE-${tipo}-AES128-GCM-SHA256`],
  [`TLS_ECDHE_${tipo}_WITH_AES_256_GCM_SHA384`, `ECDHE-${tipo}-AES256-GCM-SHA384`],
  [`TLS_ECDHE_${tipo}_WITH_CHACHA20_POLY1305_SHA256`, `ECDHE-${tipo}-CHACHA20-POLY1305`],
]);
/// Nombre en Faro y en OpenSSL.
export const GRUPOS = [['X25519MlKem768', 'X25519MLKEM768'], ['X25519', 'X25519'], ['P256', 'P-256'], ['P384', 'P-384']];
