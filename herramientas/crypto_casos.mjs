// Genera los casos de `crates/crypto/tests/datos/openssl.txt` con el módulo `crypto` de Node y con `openssl` (los dos son OpenSSL).
//
//   node herramientas/crypto_casos.mjs
//
// Un caso por línea: la operación y sus campos en hexadecimal (`-` si está vacío); el último es la respuesta. Las longitudes se eligen
// alrededor de los límites de bloque, que es donde se equivocan estas funciones.
import crypto from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { writeFileSync, mkdirSync } from 'node:fs';

// El `openssl` de macOS es LibreSSL y no sabe derivar claves: hace falta uno de verdad.
const openssl = process.env.OPENSSL ?? '/opt/homebrew/bin/openssl';
const salida = new URL('../crates/crypto/tests/datos/', import.meta.url);
const lineas = [];
const hex = (x) => (typeof x === 'number' ? String(x) : typeof x === 'string' ? x : x.length ? Buffer.from(x).toString('hex') : '-');
const caso = (op, ...campos) => lineas.push([op, ...campos.map(hex)].join(' '));

// Azar con semilla: volver a generar los datos da los mismos, salvo las claves y firmas que OpenSSL sortea.
let contador = 0;
const azar = (n) => crypto.createHash('shake256', { outputLength: n || 1 }).update(`faro ${contador++}`).digest().subarray(0, n);
const entero = (n) => azar(6).readUIntLE(0, 6) % n;
const longitud = (max) => {
  const cerca = [0, 1, 15, 16, 17, 31, 32, 33, 55, 56, 63, 64, 65, 111, 112, 127, 128, 129, 255, 256, 257, 511, 512, 513];
  return entero(2) ? Math.min(max, cerca[entero(cerca.length)]) : entero(max + 1);
};

for (const alg of ['sha1', 'sha256', 'sha384', 'sha512']) {
  for (let i = 0; i < 60; i++) {
    const datos = azar(longitud(300));
    caso('hash', alg, datos, crypto.createHash(alg).update(datos).digest());
    const clave = azar(longitud(200)), mensaje = azar(longitud(100));
    caso('hmac', alg, clave, mensaje, crypto.createHmac(alg, clave).update(mensaje).digest());
  }
}
for (const alg of ['sha256', 'sha384', 'sha512']) {
  for (let i = 0; i < 25; i++) {
    const secreto = azar(1 + longitud(80)), sal = azar(longitud(80)), info = azar(longitud(80)), n = 1 + entero(200);
    caso('hkdf', alg, secreto, sal, info, Buffer.from(crypto.hkdfSync(alg, secreto, sal, info, n)));
  }
}
for (const alg of ['sha256', 'sha384']) {
  for (const n of [1, 12, 32, 48, 49, 100, 200]) {
    const secreto = azar(48), semilla = azar(64);
    const args = ['kdf', '-binary', '-keylen', n, '-kdfopt', `digest:${alg}`, '-kdfopt', `hexsecret:${secreto.toString('hex')}`,
      '-kdfopt', `hexseed:${Buffer.concat([Buffer.from('key expansion'), semilla]).toString('hex')}`, 'TLS1-PRF'];
    caso('prf', alg, secreto, Buffer.from('key expansion'), semilla, execFileSync(openssl, args.map(String)));
  }
}

for (const [nombre, clave] of [['aes-128-gcm', 16], ['aes-256-gcm', 32], ['chacha20-poly1305', 32]]) {
  for (let i = 0; i < 120; i++) {
    const k = azar(clave), nonce = azar(12), aad = azar(longitud(80)), texto = azar(i % 20 ? longitud(700) : 1500);
    const c = crypto.createCipheriv(nombre, k, nonce, { authTagLength: 16 });
    c.setAAD(aad, { plaintextLength: texto.length });
    caso('aead', nombre, k, nonce, aad, texto, Buffer.concat([c.update(texto), c.final()]), c.getAuthTag());
  }
}

// Las claves entran y salen de OpenSSL en DER; estos prefijos son la parte fija de las de 32 bytes.
const privada = (oid, semilla) => crypto.createPrivateKey({
  key: Buffer.concat([Buffer.from(`302e020100300506032b65${oid}04220420`, 'hex'), semilla]), format: 'der', type: 'pkcs8',
});
const publica = (oid, bytes) => crypto.createPublicKey({
  key: Buffer.concat([Buffer.from(`302a300506032b65${oid}032100`, 'hex'), bytes]), format: 'der', type: 'spki',
});
const bytesDePublica = (clave) => crypto.createPublicKey(clave).export({ format: 'der', type: 'spki' }).subarray(-32);

for (let i = 0; i < 100; i++) {
  const s = azar(32);
  const u = i % 4 ? bytesDePublica(privada('6e', azar(32))) : azar(32);
  caso('x25519', s, bytesDePublica(privada('6e', s)), u, crypto.diffieHellman({ privateKey: privada('6e', s), publicKey: publica('6e', u) }));
}
for (let i = 0; i < 40; i++) {
  const s = azar(32), mensaje = azar(longitud(200)), clave = privada('70', s);
  caso('ed25519', s, bytesDePublica(clave), mensaje, crypto.sign(null, mensaje, clave));
}

for (const [curva, bytes] of [['prime256v1', 32], ['secp384r1', 48]]) {
  for (let i = 0; i < 50; i++) {
    const a = crypto.createECDH(curva), b = crypto.createECDH(curva);
    // Escalares muy pequeños y muy grandes, además de los normales.
    const s = i < 5 ? Buffer.concat([Buffer.alloc(bytes - 1), Buffer.from([i + 1])]) : azar(bytes);
    s[0] &= i % 2 ? 0xff : 0x7f;
    a.setPrivateKey(s);
    b.generateKeys();
    caso('ecdh', curva, s, a.getPublicKey(), b.getPublicKey(), a.computeSecret(b.getPublicKey()));
  }
  for (const alg of ['sha256', 'sha384', 'sha512']) {
    for (let i = 0; i < 20; i++) {
      const { privateKey, publicKey } = crypto.generateKeyPairSync('ec', { namedCurve: curva });
      const mensaje = azar(longitud(100));
      const punto = publicKey.export({ format: 'der', type: 'spki' }).subarray(-(2 * bytes + 1));
      caso('ecdsa', curva, alg, punto, mensaje, crypto.sign(alg, mensaje, { key: privateKey, dsaEncoding: 'ieee-p1363' }));
    }
  }
}

// Módulos que no son múltiplos de 8 ni de 64 bits: los de 8k+1 cambian el tamaño del bloque de PSS.
for (const [bits, exponente] of [[1024, 65537], [1025, 65537], [1031, 3], [2048, 65537], [2048, 3], [3072, 65537], [4096, 65537]]) {
  const { privateKey, publicKey } = crypto.generateKeyPairSync('rsa', { modulusLength: bits, publicExponent: exponente });
  const { n, e } = publicKey.export({ format: 'jwk' });
  const [modulo, exp] = [Buffer.from(n, 'base64url'), Buffer.from(e, 'base64url')];
  for (const [alg, largo] of [['sha1', 20], ['sha256', 32], ['sha384', 48], ['sha512', 64]]) {
    const mensaje = azar(longitud(100));
    caso('rsa-pkcs1', alg, modulo, exp, mensaje, crypto.sign(alg, mensaje, privateKey));
    for (const sal of [0, largo, 20]) {
      if (2 * largo + 2 > bits / 8) continue;
      const opciones = { key: privateKey, padding: crypto.constants.RSA_PKCS1_PSS_PADDING, saltLength: sal };
      caso('rsa-pss', alg, sal, modulo, exp, mensaje, crypto.sign(alg, mensaje, opciones));
    }
  }
}

for (let i = 0; i < 12; i++) {
  // PKCS#8 con la semilla sola: [0] de 64 bytes (RFC 9935).
  const semilla = azar(64);
  const clave = crypto.createPrivateKey({
    key: Buffer.concat([Buffer.from('3054020100300b0609608648016503040402044280 40'.replace(' ', ''), 'hex'), semilla]), format: 'der', type: 'pkcs8',
  });
  const publicKey = crypto.createPublicKey(clave);
  const { sharedKey, ciphertext } = crypto.encapsulate(publicKey);
  caso('mlkem', semilla, publicKey.export({ format: 'der', type: 'spki' }).subarray(-1184), ciphertext, sharedKey);
  // Y uno falso: OpenSSL también contesta con el secreto de rechazo.
  ciphertext[entero(ciphertext.length)] ^= 1 << entero(8);
  caso('mlkem', semilla, '-', ciphertext, crypto.decapsulate(clave, ciphertext));
}

mkdirSync(salida, { recursive: true });
writeFileSync(new URL('openssl.txt', salida), lineas.join('\n') + '\n');
console.log(`${lineas.length} casos`);
