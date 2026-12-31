// Crea los certificados de `crates/tls/tests/datos/certificados/` con OpenSSL y le pregunta a él mismo cuáles acepta.
//
//   node herramientas/tls_certificados.mjs
//
// Escribe cada certificado en `<nombre>.pem`, las claves de los servidores de prueba en `<nombre>.key` y los casos en `casos.txt`:
//
//   cadena|raíces|servidor|segundos desde 1970|veredicto de OpenSSL|lo que tiene que decir Faro
//
// Las claves son de usar y tirar: no protegen nada. Cada vez que se ejecuta salen otras, así que después hay que volver a grabar las
// conversaciones (`herramientas/tls_grabar.mjs`).
import { execFileSync, spawnSync } from 'node:child_process';
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

// El de macOS es LibreSSL y no sabe poner fechas ni firmar con Ed25519.
const openssl = process.env.OPENSSL ?? '/opt/homebrew/bin/openssl';
const salida = fileURLToPath(new URL('../crates/tls/tests/datos/certificados/', import.meta.url));
const temporal = mkdtempSync(path.join(tmpdir(), 'faro-certificados-'));
const ejecutar = (...args) => execFileSync(openssl, args, { stdio: ['ignore', 'pipe', 'pipe'] });
rmSync(salida, { recursive: true, force: true });
mkdirSync(salida, { recursive: true });

const tipos = {
  rsa: ['RSA', 'rsa_keygen_bits:2048'], rsa1024: ['RSA', 'rsa_keygen_bits:1024'], rsa4096: ['RSA', 'rsa_keygen_bits:4096'],
  p256: ['EC', 'ec_paramgen_curve:P-256'], p384: ['EC', 'ec_paramgen_curve:P-384'], p521: ['EC', 'ec_paramgen_curve:P-521'],
  ed25519: ['ED25519'],
};
const CA = ['basicConstraints=critical,CA:TRUE', 'keyUsage=critical,keyCertSign,cRLSign', 'subjectKeyIdentifier=hash'];
const NOMBRES = 'subjectAltName=DNS:ejemplo.test,DNS:*.ejemplo.test,DNS:localhost,IP:127.0.0.1,IP:::1';
const SITIO = ['basicConstraints=critical,CA:FALSE', 'keyUsage=critical,digitalSignature', 'extendedKeyUsage=serverAuth', 'authorityKeyIdentifier=keyid'];
const DESDE = '20260101000000Z', HASTA = '20360101000000Z';

const clave = (nombre) => path.join(temporal, `${nombre}.key`);
const cert = (nombre) => path.join(salida, `${nombre}.pem`);
let serie = 1000;

// `de` es quien firma; sin él, se firma a sí mismo. `comoClave` reutiliza la clave de otro.
function crear(nombre, { de, sujeto, tipo = 'p256', ext = [], desde = DESDE, hasta = HASTA, resumen = 'sha256', opciones = [], comoClave, guardarClave }) {
  const suClave = clave(comoClave ?? nombre);
  if (!comoClave) {
    const [algoritmo, ajuste] = tipos[tipo];
    ejecutar('genpkey', '-algorithm', algoritmo, ...(ajuste ? ['-pkeyopt', ajuste] : []), '-out', suClave);
  }
  const extensiones = path.join(temporal, 'ext.cnf'), peticion = path.join(temporal, 'peticion.csr');
  writeFileSync(extensiones, ext.join('\n') + '\n');
  ejecutar('req', '-new', '-key', suClave, '-subj', sujeto ?? `/CN=${nombre}`, '-utf8', '-out', peticion);
  const conClave = de ? ['-CA', cert(de), '-CAkey', clave(de)] : ['-key', suClave];
  const firmante = de ? tiposDe[de] : tipo;
  tiposDe[nombre] = comoClave ? tiposDe[comoClave] : tipo;
  ejecutar('x509', '-req', '-in', peticion, ...conClave, '-set_serial', String(serie++), '-not_before', desde, '-not_after', hasta,
    ...(firmante === 'ed25519' ? [] : [`-${resumen}`]), ...opciones.flatMap((o) => ['-sigopt', o]), '-extfile', extensiones, '-out', cert(nombre));
  if (guardarClave) writeFileSync(path.join(salida, `${nombre}.key`), readFileSync(suClave));
}
const tiposDe = {};

// Autoridades.
crear('raiz', { sujeto: '/C=ES/O=Faro/CN=Raiz de pruebas', ext: CA });
crear('raiz-rsa', { sujeto: '/C=ES/O=Faro/CN=Raiz RSA', tipo: 'rsa', ext: CA });
crear('raiz-p384', { sujeto: '/C=ES/O=Faro/CN=Raiz P-384', tipo: 'p384', ext: CA });
crear('raiz-ed25519', { sujeto: '/C=ES/O=Faro/CN=Raiz Ed25519', tipo: 'ed25519', ext: CA });
crear('raiz-caducada', { sujeto: '/O=Faro/CN=Raiz caducada', ext: CA, desde: '20160101000000Z', hasta: '20260301000000Z' });
crear('raiz-suplantada', { sujeto: '/C=ES/O=Faro/CN=Raiz de pruebas', ext: CA.slice(0, 2) });
crear('desconocida', { sujeto: '/O=Nadie/CN=Raiz desconocida', ext: CA });
const INTERMEDIA = ['basicConstraints=critical,CA:TRUE,pathlen:0', ...CA.slice(1), 'authorityKeyIdentifier=keyid'];
crear('intermedia', { de: 'raiz', sujeto: '/C=ES/O=Faro/CN=Intermedia', tipo: 'rsa', ext: INTERMEDIA });
crear('intermedia-cruzada', { de: 'raiz-caducada', sujeto: '/C=ES/O=Faro/CN=Intermedia', comoClave: 'intermedia', ext: INTERMEDIA });
crear('intermedia-larga', { de: 'raiz', sujeto: '/CN=Intermedia larga', ext: [...CA, 'authorityKeyIdentifier=keyid'] });
crear('intermedia-dos', { de: 'intermedia-larga', sujeto: '/CN=Intermedia dos', ext: [...CA, 'authorityKeyIdentifier=keyid'] });
crear('intermedia-de-mas', { de: 'intermedia', sujeto: '/CN=Intermedia de mas', ext: CA });
crear('intermedia-caducada', { de: 'raiz', sujeto: '/CN=Intermedia caducada', ext: CA, hasta: '20260301000000Z' });
crear('intermedia-debil', { de: 'raiz', sujeto: '/CN=Intermedia debil', tipo: 'rsa1024', ext: CA });
crear('intermedia-sin-permiso', { de: 'raiz', sujeto: '/CN=Un sitio cualquiera', ext: SITIO });
crear('intermedia-sin-basic', { de: 'raiz', sujeto: '/CN=Sin basicConstraints', ext: ['keyUsage=critical,keyCertSign'] });
crear('intermedia-sin-firmar', { de: 'raiz', sujeto: '/CN=Sin keyCertSign', ext: [CA[0], 'keyUsage=critical,cRLSign'] });
crear('intermedia-correo', { de: 'raiz', sujeto: '/CN=Solo correo', ext: [...CA, 'extendedKeyUsage=emailProtection'] });
crear('intermedia-limitada', { de: 'raiz', sujeto: '/CN=Limitada', ext: [...CA, 'nameConstraints=critical,permitted;DNS:ejemplo.test,permitted;IP:127.0.0.0/255.0.0.0,permitted;DNS:localhost,permitted;IP:::1/ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff'] });
crear('intermedia-excluida', { de: 'raiz', sujeto: '/CN=Excluida', ext: [...CA, 'nameConstraints=critical,excluded;DNS:ejemplo.test'] });

// Sitios.
const guardarClave = true;
crear('sitio', { de: 'intermedia', ext: [...SITIO, NOMBRES], guardarClave });
crear('sitio-rsa', { de: 'raiz-rsa', tipo: 'rsa', ext: [...SITIO, NOMBRES], guardarClave });
crear('sitio-p384', { de: 'raiz-p384', tipo: 'p384', resumen: 'sha384', ext: [...SITIO, NOMBRES], guardarClave });
crear('sitio-ed25519', { de: 'raiz-ed25519', tipo: 'ed25519', ext: [...SITIO, NOMBRES], guardarClave });
for (const resumen of ['sha384', 'sha512']) {
  crear(`firma-rsa-${resumen}`, { de: 'raiz-rsa', resumen, ext: [...SITIO, NOMBRES] });
  crear(`firma-ecdsa-${resumen}`, { de: 'raiz', resumen, ext: [...SITIO, NOMBRES] });
}
crear('firma-ecdsa384-sha256', { de: 'raiz-p384', ext: [...SITIO, NOMBRES] });
for (const [resumen, sal] of [['sha256', 32], ['sha384', 48], ['sha512', 20]]) {
  crear(`firma-pss-${resumen}`, { de: 'raiz-rsa', resumen, opciones: ['rsa_padding_mode:pss', `rsa_pss_saltlen:${sal}`], ext: [...SITIO, NOMBRES] });
}
crear('firma-sha1', { de: 'raiz-rsa', resumen: 'sha1', ext: [...SITIO, NOMBRES] });
crear('firma-md5', { de: 'raiz-rsa', resumen: 'md5', ext: [...SITIO, NOMBRES] });
crear('firma-sha224', { de: 'raiz-rsa', resumen: 'sha224', ext: [...SITIO, NOMBRES] });
crear('caducado', { de: 'raiz', hasta: '20260301123456Z', ext: [...SITIO, NOMBRES] });
crear('futuro', { de: 'raiz', desde: '20300101000000Z', ext: [...SITIO, NOMBRES] });
crear('lejano', { de: 'raiz', hasta: '20990101000000Z', ext: [...SITIO, NOMBRES] });
crear('otro', { de: 'raiz', ext: [...SITIO, 'subjectAltName=DNS:otro.test,DNS:www.otro.test'] });
crear('sin-nombres', { de: 'raiz', sujeto: '/CN=ejemplo.test', ext: SITIO });
crear('comodin-pais', { de: 'raiz', ext: [...SITIO, 'subjectAltName=DNS:*.test'] });
crear('comodin-parcial', { de: 'raiz', ext: [...SITIO, 'subjectAltName=DNS:w*.ejemplo.test,DNS:www.*.test'] });
crear('debil', { de: 'raiz', tipo: 'rsa1024', ext: [...SITIO, NOMBRES] });
crear('curva-rara', { de: 'raiz', tipo: 'p521', ext: [...SITIO, NOMBRES] });
crear('para-clientes', { de: 'raiz', ext: [...SITIO.slice(0, 2), 'extendedKeyUsage=clientAuth', NOMBRES] });
crear('solo-descifrar', { de: 'raiz-rsa', tipo: 'rsa', ext: ['keyUsage=critical,keyEncipherment', NOMBRES] });
crear('critica-rara', { de: 'raiz', ext: [...SITIO, NOMBRES, '1.2.3.4.5=critical,ASN1:UTF8String:hola'] });
crear('rara-no-critica', { de: 'raiz', ext: [...SITIO, NOMBRES, '1.2.3.4.5=ASN1:UTF8String:hola'] });
crear('autofirmado', { ext: [...CA.slice(0, 1), NOMBRES] });
crear('de-desconocida', { de: 'desconocida', ext: [...SITIO, NOMBRES] });
crear('de-suplantada', { de: 'raiz-suplantada', ext: [...SITIO.slice(0, 3), NOMBRES] });
for (const quien of ['larga', 'dos', 'de-mas', 'caducada', 'debil', 'sin-permiso', 'sin-basic', 'sin-firmar', 'correo', 'limitada', 'excluida']) {
  crear(`de-${quien}`, { de: `intermedia-${quien}`, ext: [...SITIO.slice(0, 3), NOMBRES] });
}
crear('de-limitada-otro', { de: 'intermedia-limitada', ext: [...SITIO.slice(0, 3), 'subjectAltName=DNS:ejemplo.test,DNS:otro.test'] });

// La firma del sitio con un bit cambiado.
const der = Buffer.from(readFileSync(cert('caducado'), 'utf8').replace(/-----.*-----|\s/g, ''), 'base64');
const pem = (bytes) => `-----BEGIN CERTIFICATE-----\n${bytes.toString('base64').replace(/.{64}/g, '$&\n')}\n-----END CERTIFICATE-----\n`;
const bueno = Buffer.from(readFileSync(cert('lejano'), 'utf8').replace(/-----.*-----|\s/g, ''), 'base64');
bueno[bueno.length - 1] ^= 1;
writeFileSync(cert('firma-alterada'), pem(bueno));
// El caducado con la fecha retocada: la firma ya no cubre esos bytes.
der.write('360301', der.indexOf('260301123456Z'));
writeFileSync(cert('fecha-alterada'), pem(der));

const casos = [];
const AHORA = Date.UTC(2026, 6, 1) / 1000;
// `faro` es «bien» o el nombre del error.
function caso(faro, cadena, { raices = ['raiz'], servidor = 'ejemplo.test', cuando = AHORA } = {}) {
  const [hoja, ...resto] = cadena;
  const juntar = (nombres, archivo) => {
    writeFileSync(path.join(temporal, archivo), nombres.map((n) => readFileSync(cert(n), 'utf8')).join(''));
    return path.join(temporal, archivo);
  };
  const conNombre = /^[\d.]+$|:/.test(servidor) ? '-verify_ip' : '-verify_hostname';
  const r = spawnSync(openssl, ['verify', '-CAfile', juntar(raices, 'raices.pem'), ...(resto.length ? ['-untrusted', juntar(resto, 'resto.pem')] : []),
    '-purpose', 'sslserver', '-auth_level', '2', '-attime', String(cuando), conNombre, servidor, cert(hoja)]);
  const motivo = r.status === 0 ? 'bien' : (/error \d+[^:]*: *(.*)/.exec(`${r.stdout}${r.stderr}`)?.[1] ?? 'mal').trim();
  casos.push([cadena.join(' '), raices.join(' '), servidor, cuando, motivo, faro].join('|'));
}

caso('bien', ['sitio', 'intermedia']);
caso('bien', ['sitio', 'intermedia'], { servidor: 'www.ejemplo.test' });
caso('bien', ['sitio', 'intermedia'], { servidor: '127.0.0.1' });
caso('bien', ['sitio', 'intermedia'], { servidor: '::1' });
caso('WrongName', ['sitio', 'intermedia'], { servidor: 'a.b.ejemplo.test' });
caso('WrongName', ['sitio', 'intermedia'], { servidor: '127.0.0.2' });
caso('bien', ['sitio', 'raiz', 'desconocida', 'intermedia-dos', 'intermedia']);
caso('bien', ['sitio', 'intermedia', 'intermedia', 'sitio']);
caso('IncompleteChain', ['sitio']);
caso('IncompleteChain', ['sitio', 'desconocida', 'intermedia-dos']);
caso('bien', ['sitio', 'intermedia-cruzada', 'intermedia'], { raices: ['raiz', 'raiz-caducada'] });
caso('bien', ['sitio', 'intermedia', 'intermedia-cruzada'], { raices: ['raiz', 'raiz-caducada'] });
caso('Expired', ['sitio', 'intermedia-cruzada'], { raices: ['raiz-caducada'] });
caso('UnknownRoot', ['sitio', 'intermedia', 'raiz'], { raices: ['raiz-rsa'] });
for (const [nombre, raiz] of [['sitio-rsa', 'raiz-rsa'], ['sitio-p384', 'raiz-p384'], ['sitio-ed25519', 'raiz-ed25519'], ['firma-rsa-sha384', 'raiz-rsa'],
  ['firma-rsa-sha512', 'raiz-rsa'], ['firma-ecdsa-sha384', 'raiz'], ['firma-ecdsa-sha512', 'raiz'], ['firma-ecdsa384-sha256', 'raiz-p384'],
  ['firma-pss-sha256', 'raiz-rsa'], ['firma-pss-sha384', 'raiz-rsa'], ['firma-pss-sha512', 'raiz-rsa']]) {
  caso('bien', [nombre], { raices: [raiz] });
}
caso('ObsoleteSignature', ['firma-sha1'], { raices: ['raiz-rsa'] });
caso('ObsoleteSignature', ['firma-md5'], { raices: ['raiz-rsa'] });
caso('UnsupportedSignature', ['firma-sha224'], { raices: ['raiz-rsa'] });
caso('Expired', ['caducado']);
caso('bien', ['caducado'], { cuando: Date.UTC(2026, 2, 1, 12, 34, 56) / 1000 });
caso('Expired', ['caducado'], { cuando: Date.UTC(2026, 2, 1, 12, 34, 57) / 1000 });
caso('NotYetValid', ['futuro']);
caso('NotYetValid', ['sitio', 'intermedia'], { cuando: Date.UTC(2025, 11, 31, 23, 59, 59) / 1000 });
caso('bien', ['lejano']);
caso('WrongName', ['otro']);
caso('WrongName', ['sin-nombres']);
caso('WrongName', ['comodin-pais']);
caso('WrongName', ['comodin-parcial'], { servidor: 'www.ejemplo.test' });
caso('WeakKey', ['debil']);
caso('UnsupportedKey', ['curva-rara']);
caso('NotForServers', ['para-clientes']);
caso('NotForServers', ['solo-descifrar'], { raices: ['raiz-rsa'] });
caso('UnknownCriticalExtension', ['critica-rara']);
caso('bien', ['rara-no-critica']);
caso('SelfSigned', ['autofirmado']);
caso('bien', ['autofirmado'], { raices: ['autofirmado'] });
caso('UnknownRoot', ['de-desconocida', 'desconocida']);
caso('IncompleteChain', ['de-desconocida']);
caso('BadSignature', ['de-suplantada']);
caso('BadSignature', ['de-suplantada', 'raiz-suplantada']);
caso('BadSignature', ['firma-alterada']);
caso('BadSignature', ['fecha-alterada']);
caso('bien', ['de-larga', 'intermedia-larga']);
caso('bien', ['de-dos', 'intermedia-larga', 'intermedia-dos']);
caso('ChainTooLong', ['de-de-mas', 'intermedia-de-mas', 'intermedia']);
caso('Expired', ['de-caducada', 'intermedia-caducada']);
caso('WeakKey', ['de-debil', 'intermedia-debil']);
caso('NotAnAuthority', ['de-sin-permiso', 'intermedia-sin-permiso']);
caso('NotAnAuthority', ['de-sin-basic', 'intermedia-sin-basic']);
caso('NotAnAuthority', ['de-sin-firmar', 'intermedia-sin-firmar']);
caso('NotForServers', ['de-correo', 'intermedia-correo']);
caso('bien', ['de-limitada', 'intermedia-limitada']);
caso('NameNotAllowed', ['de-limitada-otro', 'intermedia-limitada']);
caso('NameNotAllowed', ['de-excluida', 'intermedia-excluida']);
caso('IncompleteChain', ['sitio', 'intermedia'], { raices: [] .concat('desconocida') });

writeFileSync(path.join(salida, 'casos.txt'), casos.join('\n') + '\n');
rmSync(temporal, { recursive: true });
const distintos = casos.filter((c) => { const f = c.split('|'); return (f[4] === 'bien') !== (f[5] === 'bien'); });
console.log(`${casos.length} casos; OpenSSL opina otra cosa en ${distintos.length}:\n${distintos.join('\n')}`);
