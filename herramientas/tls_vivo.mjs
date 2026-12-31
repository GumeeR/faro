// Interoperabilidad en vivo: Faro contra servidores de cuatro programas distintos, todos en 127.0.0.1.
//
//   node herramientas/tls_vivo.mjs
//
// OpenSSL (con Node y con `s_server`), LibreSSL (`/usr/bin/openssl`), GnuTLS (`gnutls-serv`) y NSS (`selfserv`). Los que no estén instalados
// se saltan, y lo dice. No usa la red: todo pasa en este equipo.
import { execFileSync } from 'node:child_process';
import { existsSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { CIFRADOS_12, CIFRADOS_13, GRUPOS, cadena, clave, conversador, identidades, servidorExterno, servidorNode } from './tls_servidores.mjs';

const temporal = mkdtempSync(path.join(tmpdir(), 'faro-tls-'));
const faro = conversador();
const cuenta = {};
let mal = 0;

// Habla con un servidor y compara lo que cuenta Faro con lo que se esperaba: trozos o expresiones que tienen que aparecer en la respuesta.
async function probar(programa, nombre, servidor, escenario, esperado) {
  const respuestas = await faro.hablar({ puerto: servidor.puerto, ...escenario });
  const bien = esperado.every((e) => (e instanceof RegExp ? e.test(respuestas.at(-1)) : respuestas.at(-1).includes(e))) && !respuestas.some((r) => r.startsWith('MAL'));
  (cuenta[programa] ??= [0, 0])[bien ? 0 : 1]++;
  if (!bien) { mal++; console.log(`MAL  ${programa} · ${nombre}\n     esperaba ${esperado.join(', ')}\n     ${respuestas.join('\n     ')}\n${servidor.registro?.().slice(-600) ?? ''}`); }
}

// ---- Node: cada versión, cifrado, grupo e identidad; tamaños; reanudación; rechazos.
const V12 = { minVersion: 'TLSv1.2', maxVersion: 'TLSv1.2' };
async function conNode(nombre, identidad, servidor, cliente, esperado) {
  const s = await servidorNode(identidad, servidor);
  await probar('Node', nombre, s, { raices: identidades[identidad].raices, pide: 1000, ...cliente }, esperado);
  s.cerrar();
}
for (const [iana, nombre] of CIFRADOS_12) {
  for (const [grupo, curva] of GRUPOS.slice(1)) {
    for (const identidad of nombre.includes('RSA-') ? ['rsa'] : ['p256', 'p384', 'ed25519']) {
      await conNode(`1.2 ${nombre} ${curva} ${identidad}`, identidad, { ...V12, ciphers: nombre, ecdhCurve: curva }, {}, ['bien', iana, `grupo=${grupo}`]);
    }
  }
}
for (const cifrado of CIFRADOS_13) {
  for (const [grupo, curva] of GRUPOS) {
    for (const identidad of ['rsa', 'p256', 'p384', 'ed25519']) {
      await conNode(`1.3 ${cifrado} ${curva} ${identidad}`, identidad, { ciphers: cifrado, ecdhCurve: curva }, {}, ['bien', cifrado, `grupo=${grupo}`]);
    }
    await conNode(`1.3 reanudar ${cifrado} ${curva}`, 'p256', { ciphers: cifrado, ecdhCurve: curva }, { sesiones: 'si', veces: 3 }, ['bien', 'reanudada=true']);
  }
}
for (const pide of [0, 1, 16383, 16384, 16385, 65536, 1_000_000]) {
  await conNode(`1.3 ${pide} bytes`, 'p256', {}, { pide }, [`bytes=${pide} `]);
  await conNode(`1.2 ${pide} bytes`, 'rsa', V12, { pide }, [`bytes=${pide} `]);
}
await conNode('nada en común', 'rsa', { ...V12, ciphers: 'AES128-SHA' }, {}, ['error', 'no hay ningún cifrado']);
await conNode('versión antigua', 'rsa', { minVersion: 'TLSv1.3' }, { version: '1.2' }, ['error', 'no admite TLS']);
await conNode('raíz desconocida', 'p256', {}, { raices: 'raiz-rsa' }, ['error', '«Raiz de pruebas»']);
await conNode('otro nombre', 'p256', {}, { servidor: 'otro.test' }, ['error', 'no es de «otro.test»']);
await conNode('por dirección IP', 'p256', {}, { servidor: '127.0.0.1' }, ['bien']);
await conNode('exige certificado de cliente', 'p256', { requestCert: true, rejectUnauthorized: true, ca: cadena(identidades.p256) }, {}, ['error']);
await conNode('sin ALPN en común', 'p256', { ALPNProtocols: ['otro'] }, { alpn: 'h2' }, ['error', 'no admite el protocolo']);

// ---- Programas externos. Contestan a «GET /» con una página.
const pagina = ['bien', 'version='];
async function conPrograma(programa, nombre, ejecutable, identidad, argumentos, cliente, esperado, entorno) {
  let s;
  try { s = await servidorExterno(ejecutable, argumentos, entorno); } catch (e) {
    mal++;
    return console.log(`MAL  ${programa} · ${nombre}: ${e.message}`);
  }
  await probar(programa, nombre, s, { raices: identidades[identidad].raices, ...cliente }, esperado);
  s.cerrar();
}
const archivos = {};
for (const [nombre, id] of Object.entries(identidades)) {
  archivos[nombre] = path.join(temporal, `${nombre}.pem`);
  writeFileSync(archivos[nombre], cadena(id));
}
const sServer = (identidad, ...extra) => (puerto) => ['s_server', '-accept', `127.0.0.1:${puerto}`, '-cert', archivos[identidad],
  '-cert_chain', archivos[identidad], '-key', clave(identidades[identidad]), '-www', '-quiet', ...extra].filter(Boolean);

const openssl = process.env.OPENSSL ?? '/opt/homebrew/bin/openssl';
if (existsSync(openssl)) {
  const probarlo = (nombre, identidad, extra, cliente, esperado) => conPrograma('OpenSSL s_server', nombre, openssl, identidad, sServer(identidad, ...extra), cliente, [...pagina, ...esperado]);
  await probarlo('con galleta', 'p256', ['-stateless', '-tls1_3'], {}, ['version=1.3']);
  await probarlo('con galleta y otro grupo', 'p256', ['-stateless', '-tls1_3', '-groups', 'P-384'], {}, ['grupo=P384']);
  for (const relleno of [1, 512, 16384]) await probarlo(`relleno ${relleno}`, 'rsa', ['-tls1_3', '-record_padding', String(relleno)], {}, ['version=1.3']);
  for (const trozo of [512, 700]) {
    await probarlo(`1.3 en registros de ${trozo}`, 'rsa', ['-tls1_3', '-max_send_frag', String(trozo)], {}, ['version=1.3']);
    await probarlo(`1.2 en registros de ${trozo}`, 'rsa', ['-tls1_2', '-max_send_frag', String(trozo)], {}, ['version=1.2']);
  }
  await probarlo('muchos pases', 'p256', ['-tls1_3', '-num_tickets', '9'], { sesiones: 'si', veces: 4 }, ['reanudada=true']);
  await probarlo('sin pases', 'p256', ['-tls1_3', '-num_tickets', '0'], { sesiones: 'si', veces: 2 }, ['reanudada=false']);
  await probarlo('pide certificado', 'p256', ['-verify', '1'], {}, ['version=1.3']);
  await probarlo('pide certificado en 1.2', 'p256', ['-verify', '1', '-tls1_2'], {}, ['version=1.2']);
  await probarlo('sin maestro extendido', 'rsa', ['-tls1_2', '-no_ems'], {}, ['version=1.2']);
  await probarlo('sin 1.3', 'rsa', ['-no_tls1_3'], {}, ['version=1.2']);
} else console.log('sin OpenSSL');

if (existsSync('/usr/bin/openssl')) {
  const libre = (identidad, ...extra) => (puerto) => ['s_server', '-accept', String(puerto), '-cert', `${archivos[identidad]}`, '-key', clave(identidades[identidad]), '-www', '-quiet', ...extra];
  // Este servidor manda la página y cuelga sin despedirse. Faro tiene que decir que falta la despedida y dar lo que ha llegado.
  for (const [version, opcion] of [['1.2', '-tls1_2'], ['1.3', '-tls1_3']]) {
    for (const [grupo, curva] of [['X25519', 'X25519'], ['P256', 'P-256'], ['P384', 'P-384']]) {
      for (const identidad of ['rsa', 'p384']) {
        await conPrograma('LibreSSL', `${version} ${curva} ${identidad}`, '/usr/bin/openssl', identidad, libre(identidad, opcion, '-groups', curva), {}, [`version=${version}`, `grupo=${grupo}`, 'se ha cortado', /bytes=[1-9]/]);
      }
    }
  }
} else console.log('sin LibreSSL');

const gnutls = '/opt/homebrew/bin/gnutls-serv';
if (existsSync(gnutls)) {
  const serv = (identidad, prioridad) => (puerto) => ['--http', '-a', '-p', String(puerto), '--x509certfile', archivos[identidad], '--x509keyfile', clave(identidades[identidad]), '--priority', prioridad];
  for (const version of ['1.2', '1.3']) {
    for (const cifrado of ['AES-128-GCM', 'AES-256-GCM', 'CHACHA20-POLY1305']) {
      for (const identidad of ['rsa', 'p256']) {
        await conPrograma('GnuTLS', `${version} ${cifrado} ${identidad}`, gnutls, identidad, serv(identidad, `NORMAL:-VERS-ALL:+VERS-TLS${version}:-CIPHER-ALL:+${cifrado}`), {}, [...pagina, `version=${version}`, cifrado.replaceAll('-', '_')]);
      }
    }
    for (const [grupo, nombre] of [['X25519', 'X25519'], ['P256', 'SECP256R1'], ['P384', 'SECP384R1']]) {
      await conPrograma('GnuTLS', `${version} ${nombre}`, gnutls, 'p384', serv('p384', `NORMAL:-VERS-ALL:+VERS-TLS${version}:-GROUP-ALL:+GROUP-${nombre}`), {}, [...pagina, `grupo=${grupo}`]);
    }
  }
  await conPrograma('GnuTLS', 'reanudar', gnutls, 'p256', serv('p256', 'NORMAL'), { sesiones: 'si', veces: 2 }, [...pagina, 'reanudada=true']);
} else console.log('sin GnuTLS');

const [certutil, pk12util, selfserv] = ['certutil', 'pk12util', 'selfserv'].map((p) => `/opt/homebrew/bin/${p}`);
if (existsSync(selfserv) && existsSync(openssl)) {
  const almacen = path.join(temporal, 'nss');
  execFileSync('mkdir', [almacen]);
  execFileSync(certutil, ['-N', '-d', almacen, '--empty-password']);
  for (const identidad of ['rsa', 'p256', 'p384']) {
    const p12 = path.join(temporal, `${identidad}.p12`);
    execFileSync(openssl, ['pkcs12', '-export', '-in', archivos[identidad], '-inkey', clave(identidades[identidad]), '-name', identidad, '-passout', 'pass:x', '-out', p12]);
    execFileSync(pk12util, ['-i', p12, '-d', almacen, '-W', 'x'], { stdio: 'ignore' });
  }
  const serv = (identidad, ...extra) => (puerto) => ['-d', almacen, '-p', String(puerto), ...(identidad === 'rsa' ? ['-n', 'rsa'] : ['-e', identidad]), ...extra];
  for (const [version, rango] of [['1.2', 'tls1.2:tls1.2'], ['1.3', 'tls1.3:tls1.3']]) {
    for (const identidad of ['rsa', 'p256', 'p384']) {
      for (const [grupo, nombre] of [['X25519', 'x25519'], ['P256', 'P256'], ['P384', 'P384'], ...(version === '1.3' ? [['X25519MlKem768', 'x25519mlkem768']] : [])]) {
        // En 1.2, NSS exige tener activada también la curva del certificado.
        if (version === '1.2' && identidad !== 'rsa' && identidad !== grupo.toLowerCase()) continue;
        await conPrograma('NSS', `${version} ${nombre} ${identidad}`, selfserv, identidad, serv(identidad, '-V', rango, '-I', nombre), {}, [...pagina, `version=${version}`, `grupo=${grupo}`]);
      }
    }
  }
} else console.log('sin NSS');

faro.cerrar();
rmSync(temporal, { recursive: true });
for (const [programa, [bien, fallos]] of Object.entries(cuenta)) console.log(`${programa}: ${bien} bien, ${fallos} mal`);
process.exit(mal ? 1 : 0);
