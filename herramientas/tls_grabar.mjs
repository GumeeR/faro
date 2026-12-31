// Graba conversaciones de Faro con servidores de Node en este mismo equipo, para repetirlas sin red en `cargo test`.
//
//   node herramientas/tls_grabar.mjs
//
// Hay que volver a ejecutarlo si cambian los certificados de prueba o cualquier byte de lo que manda Faro.
import { readdirSync, rmSync } from 'node:fs';
import { CIFRADOS_12, CIFRADOS_13, GRUPOS, conversador, identidades, raiz, servidorNode } from './tls_servidores.mjs';

const carpeta = `${raiz}/crates/tls/tests/datos/conversaciones`;
for (const archivo of readdirSync(carpeta)) if (archivo.endsWith('.txt')) rmSync(`${carpeta}/${archivo}`);

const faro = conversador();
let mal = 0;
async function grabar(nombre, identidad, servidor, cliente, esperado) {
  const s = await servidorNode(identidad, servidor);
  const respuestas = await faro.hablar({ grabar: nombre, puerto: s.puerto, raices: identidades[identidad].raices, pide: 300, ...cliente });
  s.cerrar();
  const bien = respuestas.every((r) => r.startsWith('bien')) && esperado.every((e) => respuestas.at(-1).includes(e));
  if (!bien) mal++;
  console.log(`${bien ? 'bien' : 'MAL '} ${nombre}: ${respuestas.join(' / ')}`);
}

const V12 = { minVersion: 'TLSv1.2', maxVersion: 'TLSv1.2' };
for (const [iana, nombre] of CIFRADOS_12) {
  await grabar(`12-${nombre.toLowerCase()}`, nombre.includes('ECDSA') ? 'p256' : 'rsa', { ...V12, ciphers: nombre }, {}, ['version=1.2', iana]);
}
for (const [grupo, nombre] of GRUPOS.slice(1)) {
  await grabar(`12-grupo-${grupo.toLowerCase()}`, 'p384', { ...V12, ecdhCurve: nombre }, {}, ['version=1.2', `grupo=${grupo}`]);
}
await grabar('12-alpn-y-certificado', 'rsa', { ...V12, ALPNProtocols: ['http/1.1'], requestCert: true, rejectUnauthorized: false }, { alpn: 'h2,http/1.1', version: '1.2' }, ['alpn=http/1.1']);
await grabar('12-ed25519', 'ed25519', V12, {}, ['version=1.2']);
for (const cifrado of CIFRADOS_13) {
  await grabar(`13-${cifrado.toLowerCase().replaceAll('_', '-')}`, 'p256', { ciphers: cifrado }, {}, ['version=1.3', cifrado]);
}
for (const [grupo, nombre] of GRUPOS) {
  await grabar(`13-grupo-${grupo.toLowerCase()}`, 'rsa', { ecdhCurve: nombre }, { grupo }, [`grupo=${grupo}`]);
}
// El cliente manda la clave de un grupo y el servidor quiere otro: hay que repetir el saludo.
await grabar('13-repetir-saludo', 'p384', { ecdhCurve: 'P-384' }, {}, ['grupo=P384']);
await grabar('13-ed25519', 'ed25519', {}, {}, ['version=1.3']);
await grabar('13-alpn-y-certificado', 'p256', { ALPNProtocols: ['h2'], requestCert: true, rejectUnauthorized: false }, { alpn: 'h2,http/1.1' }, ['alpn=h2']);
await grabar('13-reanudar', 'p256', {}, { sesiones: 'si', veces: 2 }, ['reanudada=true']);
await grabar('13-reanudar-repitiendo', 'p256', { ecdhCurve: 'P-256', ciphers: 'TLS_AES_256_GCM_SHA384' }, { sesiones: 'si', veces: 2 }, ['reanudada=true', 'grupo=P256']);
await grabar('13-respuesta-larga', 'p256', { ciphers: 'TLS_CHACHA20_POLY1305_SHA256' }, { pide: 40000 }, ['bytes=40000']);
faro.cerrar();
if (mal) { console.log(`${mal} mal`); process.exit(1); }
